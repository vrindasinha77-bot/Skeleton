use crate::io_backend::RealIoBackend;
use crate::range_map::{
    deserialize_snapshot, serialize_snapshot, RangeMap, RangeMapEntry,
};
use crate::wal_error::WalError;
use crate::wal_reader::WalReader;
use crate::wal_writer::WalWriter;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

// ── File-name constants ───────────────────────────────────────────────────────

/// Primary data file — append-only record store.
const MASTER_FILE: &str = "master.dat";
/// Write-Ahead Log file.
const WAL_FILE: &str = "wal.log";
/// Snapshot file — serialised RangeMap used by checkpoint.
const SNAPSHOT_FILE: &str = "snapshot.bin";
/// Temporary snapshot file written during checkpoint, then renamed.
const SNAPSHOT_TMP: &str = "snapshot.tmp";

/// Where a committed record landed in `master.dat`. `length` includes the
/// trailing newline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppendOutcome {
    pub seq: u64,
    pub offset: u64,
    pub length: u64,
}

/// What startup recovery found. `StorageEngine::new` logs it once.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RecoveryReport {
    pub snapshot_loaded: bool,
    pub snapshot_entries: usize,
    pub committed_loaded: usize,
    pub replayed: usize,
    pub truncated_tail_discarded: bool,
}

// ── CheckpointManager ────────────────────────────────────────────────────────

/// Tracks committed entry count and triggers WAL rotation at a configurable
/// threshold (default 10,000 entries, per Requirement 5.1).
///
/// When `record_commit` returns `true`, the caller should immediately invoke
/// `run_checkpoint`.  No new `append` calls may be issued until the checkpoint
/// completes (single-threaded; locking is out of scope per the design doc).
pub struct CheckpointManager {
    threshold: usize,
    committed_since_checkpoint: usize,
}

impl CheckpointManager {
    pub fn new(threshold: usize) -> Self {
        Self { threshold, committed_since_checkpoint: 0 }
    }

    /// Increment the commit counter.  Returns `true` when the threshold is
    /// reached; the caller must trigger a checkpoint in that case.
    pub fn record_commit(&mut self) -> bool {
        self.committed_since_checkpoint += 1;
        self.committed_since_checkpoint >= self.threshold
    }

    /// Atomically:
    /// 1. Serialise `range_map` to a temp file and fsync.
    /// 2. Rename the temp file to the canonical snapshot path.
    /// 3. Truncate `wal.log` to zero bytes and reset `WalWriter::next_seq`.
    /// 4. Reset the commit counter.
    ///
    /// If any step fails `wal.log` is left unchanged and
    /// `Err(WalError::CheckpointFailed)` is returned (Requirement 5.3).
    pub fn run_checkpoint(
        &mut self,
        range_map: &RangeMap,
        wal_writer: &mut WalWriter<RealIoBackend>,
        snapshot_dir: &Path,
    ) -> Result<(), WalError> {
        let tmp_path  = snapshot_dir.join(SNAPSHOT_TMP);
        let snap_path = snapshot_dir.join(SNAPSHOT_FILE);

        // Determine last committed seq from the range map.
        let last_seq = range_map.keys().copied().max().unwrap_or(0);

        // ── Step 1: write snapshot to temp file ──────────────────────────────
        let result: Result<(), WalError> = (|| {
            let mut tmp = File::create(&tmp_path)
                .map_err(|_| WalError::CheckpointFailed)?;
            serialize_snapshot(range_map, last_seq, &mut tmp)
                .map_err(|_| WalError::CheckpointFailed)?;
            tmp.sync_all()
                .map_err(|_| WalError::CheckpointFailed)?;
            Ok(())
        })();
        if let Err(e) = result {
            let _ = fs::remove_file(&tmp_path);
            return Err(e);
        }

        // ── Step 2: atomic rename ─────────────────────────────────────────────
        fs::rename(&tmp_path, &snap_path)
            .map_err(|_| WalError::CheckpointFailed)?;

        // ── Step 3: truncate wal.log ──────────────────────────────────────────
        // wal_writer exposes next_seq; we reset it after truncation.
        let wal_path = snapshot_dir.join(WAL_FILE);
        {
            let f = OpenOptions::new()
                .write(true)
                .open(&wal_path)
                .map_err(|_| WalError::CheckpointFailed)?;
            f.set_len(0)
                .map_err(|_| WalError::CheckpointFailed)?;
        }

        // Reset WalWriter so next entries get seq numbers above last_seq.
        wal_writer.next_seq = last_seq + 1;

        // ── Step 4: reset counter ─────────────────────────────────────────────
        self.committed_since_checkpoint = 0;
        Ok(())
    }
}

// ── StorageEngine ─────────────────────────────────────────────────────────────

/// Append-only storage engine for the Switch Server (Pillar 5 — The Connector).
///
/// # Write protocol (three phases, all durable)
/// 1. `wal.log` ← pending entry (fsync)
/// 2. `master.dat` ← formatted record (fsync)
/// 3. `wal.log` ← commit marker `0xFF` (fsync)
///
/// # Startup recovery
/// `new()` runs before accepting any writes:
/// - Loads the snapshot (if present) to seed the RangeMap.
/// - Replays WAL entries newer than the snapshot's `last_seq`.
/// - Uncommitted entries are written to `master.dat` and committed.
/// - Committed entries populate the RangeMap.
///
/// # Record format in `master.dat`  (CRITICAL INVARIANT — do not change)
/// ```text
/// [ID] | [APP] | [DATA]\n
/// ```
pub struct StorageEngine {
    master: File,
    dir:    PathBuf,
    wal:    WalWriter<RealIoBackend>,
    range_map: RangeMap,
    checkpoint: CheckpointManager,
}

impl StorageEngine {
    /// Open (or create) the storage engine rooted at `dir`.
    ///
    /// Runs full WAL recovery before returning.
    pub fn new(dir: &Path) -> Result<Self, WalError> {
        fs::create_dir_all(dir)?;

        let master_path   = dir.join(MASTER_FILE);
        let wal_path      = dir.join(WAL_FILE);
        let snapshot_path = dir.join(SNAPSHOT_FILE);

        // Open master.dat.
        let mut master = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .open(&master_path)?;

        // ── Recovery ──────────────────────────────────────────────────────────
        let (range_map, report) = recover(
            &master_path,
            &wal_path,
            &snapshot_path,
            &mut master,
        )?;
        log::info!(
            "storage recovery in {}: snapshot_loaded={} snapshot_entries={} committed_loaded={} replayed={} truncated_tail_discarded={}",
            dir.display(),
            report.snapshot_loaded,
            report.snapshot_entries,
            report.committed_loaded,
            report.replayed,
            report.truncated_tail_discarded
        );

        // Open WalWriter (scans wal.log to set next_seq correctly).
        let wal = WalWriter::<RealIoBackend>::open(&wal_path)?;

        Ok(Self {
            master,
            dir: dir.to_path_buf(),
            wal,
            range_map,
            checkpoint: CheckpointManager::new(10_000),
        })
    }

    /// Test shorthand for `append_record` that returns only the sequence number.
    #[cfg(test)]
    pub fn append(&mut self, app_id: &str, data: &str) -> Result<u64, WalError> {
        self.append_record(app_id, data).map(|outcome| outcome.seq)
    }

    /// Append a record using the WAL three-phase protocol.
    ///
    /// Returns the sequence number and where the record was stored.
    pub fn append_record(&mut self, app_id: &str, data: &str) -> Result<AppendOutcome, WalError> {
        let record  = format!("[{}] | [{}] | [{}]\n", self.wal.next_seq, app_id, data);
        let payload = record.as_bytes();

        // Phase 1 — WAL pre-write.
        let offset = self.master.seek(SeekFrom::End(0))?;
        let (seq, wal_offset) = self.wal.append_entry(offset, payload)?;

        // Phase 2 — write to master.dat.
        self.master.write_all(payload).map_err(WalError::IoError)?;
        self.master.sync_all().map_err(WalError::IoError)?;

        // Phase 3 — commit WAL entry.
        self.wal.commit_entry(seq, wal_offset)?;

        // Update in-memory index.
        self.range_map.insert(seq, RangeMapEntry {
            offset,
            length: payload.len() as u64,
        });

        // Trigger checkpoint if threshold reached.
        if self.checkpoint.record_commit() {
            let dir = self.dir.clone();
            self.checkpoint.run_checkpoint(
                &self.range_map,
                &mut self.wal,
                &dir,
            )?;
        }

        Ok(AppendOutcome { seq, offset, length: payload.len() as u64 })
    }

    /// Read a record by sequence number.  Returns `None` if not found.
    pub fn read(&mut self, seq: u64) -> Option<String> {
        let entry = self.range_map.get(&seq).cloned()?;
        self.master.seek(SeekFrom::Start(entry.offset)).ok()?;
        let mut buf = vec![0u8; entry.length as usize];
        self.master.read_exact(&mut buf).ok()?;
        String::from_utf8(buf).ok()
    }

    /// Copy of every `(seq, offset, length)` in the range map, in seq order.
    pub fn range_entries(&self) -> Vec<(u64, RangeMapEntry)> {
        self.range_map.iter().map(|(seq, entry)| (*seq, entry.clone())).collect()
    }
}

// ── Full recovery ─────────────────────────────────────────────────────────────

/// Rebuild the RangeMap from snapshot + WAL and replay any uncommitted entries.
///
/// Steps (Requirements 3.1–3.7, 4.1–4.3, 5.4):
/// 1. If a snapshot exists, load it → initial RangeMap + `last_seq`.
/// 2. If `wal.log` is missing, create it and return the snapshot map.
/// 3. Walk WAL entries in sequence order:
///    - seq ≤ last_seq  → already in snapshot; skip.
///    - seq > last_seq, committed   → add to RangeMap.
///    - seq > last_seq, uncommitted → write payload to master.dat,
///                                    fsync, commit WAL entry.
fn recover(
    master_path: &Path,
    wal_path:    &Path,
    snapshot_path: &Path,
    master: &mut File,
) -> Result<(RangeMap, RecoveryReport), WalError> {
    let mut report = RecoveryReport::default();
    // ── 1. Load snapshot if present ───────────────────────────────────────────
    let (mut range_map, last_seq) = if snapshot_path.exists() {
        let mut f = File::open(snapshot_path)?;
        let (last_seq, map) = deserialize_snapshot(&mut f)?;
        report.snapshot_loaded = true;
        report.snapshot_entries = map.len();
        (map, last_seq)
    } else {
        (RangeMap::new(), 0u64)
    };

    // ── 2. Create wal.log if missing ──────────────────────────────────────────
    if !wal_path.exists() {
        File::create(wal_path)?;
        return Ok((range_map, report));
    }

    // ── 3. Replay WAL ─────────────────────────────────────────────────────────
    // Collect entries first so we can open a separate write handle to
    // master.dat and a WalWriter for the commit step.
    let (entries, discarded_tail_at) = {
        let mut reader = WalReader::open(wal_path)?;
        let mut v = Vec::new();
        loop {
            match reader.next_entry()? {
                None        => break,
                Some(entry) => v.push(entry),
            }
        }
        (v, reader.discarded_tail_offset())
    };

    // A crash can leave a partial entry at the end of wal.log. Cut it off so
    // new entries are not appended after garbage, which would make the next
    // startup see mid-file corruption.
    if let Some(valid_len) = discarded_tail_at {
        report.truncated_tail_discarded = true;
        let wal = OpenOptions::new().write(true).open(wal_path)?;
        wal.set_len(valid_len)?;
        wal.sync_all()?;
        log::warn!("storage recovery: cut wal.log back to {} bytes to drop a partial entry", valid_len);
    }

    // Open a temporary WalWriter just for committing uncommitted entries.
    // A fresh WalWriter will be opened by StorageEngine::new() afterwards;
    // that is fine because WalWriter::open scans for the highest seq.
    let mut wal_writer = WalWriter::<RealIoBackend>::open(wal_path)?;

    for entry in entries {
        if entry.seq <= last_seq {
            // Already accounted for in the snapshot — skip.
            continue;
        }

        if entry.committed {
            report.committed_loaded += 1;
            // Simply populate the range map.
            range_map.insert(entry.seq, RangeMapEntry {
                offset: entry.offset,
                length: entry.length,
            });
        } else {
            report.replayed += 1;
            // Uncommitted — write payload to master.dat at the recorded
            // offset (idempotent: same offset, same bytes).
            master.seek(SeekFrom::Start(entry.offset))?;
            master.write_all(&entry.payload)?;
            master.sync_all()?;

            // Commit the WAL entry.
            // We need the entry's start position in wal.log to seek back
            // to the marker byte.  WalWriter::open already scanned the
            // file, so we re-derive the offset by scanning manually.
            let wal_offset = wal_entry_file_offset(wal_path, entry.seq)?;
            wal_writer.commit_entry(entry.seq, wal_offset)?;

            // Add to range map.
            range_map.insert(entry.seq, RangeMapEntry {
                offset: entry.offset,
                length: entry.length,
            });
        }
    }

    // Verify master.dat exists (it may have been created for the first time
    // during replay above).
    if !master_path.exists() {
        File::create(master_path)?;
    }

    Ok((range_map, report))
}

/// Scan `wal.log` linearly and return the byte offset at which the entry with
/// `target_seq` begins.  Used during recovery to commit uncommitted entries.
fn wal_entry_file_offset(wal_path: &Path, target_seq: u64) -> Result<u64, WalError> {
    use crate::wal_entry::WalEntry;
    use std::io::BufReader;

    let file = File::open(wal_path)?;
    let mut reader = BufReader::new(file);
    let mut offset: u64 = 0;

    loop {
        match WalEntry::deserialize(&mut reader)? {
            None => return Err(WalError::RecoveryFailed),
            Some(entry) => {
                if entry.seq == target_seq {
                    return Ok(offset);
                }
                // Advance: header(24) + payload(length) + marker(1)
                offset += 24 + entry.length + 1;
            }
        }
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn open_engine(dir: &tempfile::TempDir) -> StorageEngine {
        StorageEngine::new(dir.path()).expect("StorageEngine::new")
    }

    fn open_engine_with_threshold(dir: &tempfile::TempDir, threshold: usize) -> StorageEngine {
        let mut e = open_engine(dir);
        e.checkpoint = CheckpointManager::new(threshold);
        e
    }

    // ── Basic behaviour ───────────────────────────────────────────────────────

    #[test]
    fn new_creates_master_and_wal_files() {
        let dir = tempdir().unwrap();
        let _e = open_engine(&dir);
        assert!(dir.path().join(MASTER_FILE).exists());
        assert!(dir.path().join(WAL_FILE).exists());
    }

    #[test]
    fn append_returns_incrementing_seq() {
        let dir = tempdir().unwrap();
        let mut e = open_engine(&dir);
        let s1 = e.append("flight", "booking 1").unwrap();
        let s2 = e.append("ghost",  "counsel 1").unwrap();
        let s3 = e.append("flight", "booking 2").unwrap();
        assert!(s1 < s2 && s2 < s3);
    }

    #[test]
    fn read_returns_exact_record_written() {
        let dir = tempdir().unwrap();
        let mut e = open_engine(&dir);
        let seq = e.append("flight", "Booked seat 14A").unwrap();
        let record = e.read(seq).expect("record must exist");
        assert!(record.contains("flight"));
        assert!(record.contains("Booked seat 14A"));
    }

    #[test]
    fn read_unknown_seq_returns_none() {
        let dir = tempdir().unwrap();
        let mut e = open_engine(&dir);
        assert!(e.read(999).is_none());
    }

    #[test]
    fn multiple_records_all_readable() {
        let dir = tempdir().unwrap();
        let mut e = open_engine(&dir);
        let pairs: &[(&str, &str)] = &[
            ("flight", "seat 1A"),
            ("ghost",  "counsel session"),
            ("flight", "seat 22B"),
        ];
        let mut seqs = Vec::new();
        for &(app, data) in pairs {
            seqs.push(e.append(app, data).unwrap());
        }
        for (i, &seq) in seqs.iter().enumerate() {
            let record = e.read(seq).expect("must exist");
            assert!(record.contains(pairs[i].0));
            assert!(record.contains(pairs[i].1));
        }
    }

    // ── WAL state ─────────────────────────────────────────────────────────────

    #[test]
    fn wal_entries_are_committed_after_append() {
        let dir = tempdir().unwrap();
        let wal_path = dir.path().join(WAL_FILE);
        {
            let mut e = open_engine(&dir);
            e.append("flight", "data1").unwrap();
            e.append("flight", "data2").unwrap();
        }
        let mut reader = WalReader::open(&wal_path).unwrap();
        let mut committed = 0;
        while let Some(entry) = reader.next_entry().unwrap() {
            assert!(entry.committed);
            committed += 1;
        }
        assert_eq!(committed, 2);
    }

    #[test]
    fn master_dat_matches_range_map() {
        let dir = tempdir().unwrap();
        let mut e = open_engine(&dir);
        let seq = e.append("flight", "verify offset").unwrap();
        let entry = e.range_map.get(&seq).cloned().unwrap();
        let content = e.read(seq).unwrap();
        assert_eq!(content.len() as u64, entry.length);
    }

    // ── Recovery: committed entries ───────────────────────────────────────────

    #[test]
    fn range_map_rebuilt_from_committed_wal_after_restart() {
        let dir = tempdir().unwrap();
        let seq;
        {
            let mut e = open_engine(&dir);
            seq = e.append("flight", "persist me").unwrap();
        }
        let mut e2 = open_engine(&dir);
        let record = e2.read(seq).expect("record must survive restart");
        assert!(record.contains("persist me"));
    }

    // ── Recovery: uncommitted entries replayed ────────────────────────────────

    #[test]
    fn uncommitted_wal_entry_is_replayed_on_restart() {
        use crate::wal_writer::WalWriter;
        use crate::io_backend::RealIoBackend;

        let dir = tempdir().unwrap();
        let wal_path    = dir.path().join(WAL_FILE);
        let master_path = dir.path().join(MASTER_FILE);

        // Write one committed record normally.
        let committed_seq;
        {
            let mut e = open_engine(&dir);
            committed_seq = e.append("flight", "committed").unwrap();
        }

        // Simulate a crash: inject an uncommitted WAL entry directly, then
        // write the payload bytes to master.dat as if the crash happened
        // after master.dat write but before the commit marker flip.
        let uncommitted_seq;
        let uncommitted_payload = b"[2] | [ghost] | [crash-payload]\n";
        {
            let mut wal_w = WalWriter::<RealIoBackend>::open(&wal_path).unwrap();
            let master_len = std::fs::metadata(&master_path).unwrap().len();
            let (_seq, _wal_off) = wal_w.append_entry(master_len, uncommitted_payload).unwrap();
            uncommitted_seq = wal_w.next_seq - 1;
            // Write to master.dat but do NOT call commit_entry — simulating crash.
            let mut mf = OpenOptions::new().write(true).open(&master_path).unwrap();
            mf.seek(SeekFrom::End(0)).unwrap();
            mf.write_all(uncommitted_payload).unwrap();
            mf.sync_all().unwrap();
            // Drop without committing.
        }

        // Recovery should replay the uncommitted entry and commit it.
        let mut e2 = open_engine(&dir);
        // Both records must be in the range map.
        assert!(e2.read(committed_seq).is_some(), "committed record must survive");
        let recovered = e2.read(uncommitted_seq);
        assert!(recovered.is_some(), "uncommitted record must be replayed");
        assert!(recovered.unwrap().contains("crash-payload"));

        // WAL entry must now be committed.
        let mut reader = WalReader::open(&wal_path).unwrap();
        while let Some(entry) = reader.next_entry().unwrap() {
            assert!(entry.committed, "all entries must be committed after recovery");
        }
    }

    // ── Recovery: missing wal.log ─────────────────────────────────────────────

    #[test]
    fn missing_wal_log_starts_fresh() {
        let dir = tempdir().unwrap();
        // Don't create any files; engine must handle a completely fresh dir.
        let mut e = open_engine(&dir);
        let seq = e.append("flight", "first ever").unwrap();
        assert!(e.read(seq).is_some());
    }

    // ── Checkpoint ────────────────────────────────────────────────────────────

    #[test]
    fn checkpoint_fires_at_threshold() {
        let dir = tempdir().unwrap();
        // Use threshold=3 so we can trigger it in a small test.
        let mut e = open_engine_with_threshold(&dir, 3);
        for i in 0..3u32 {
            e.append("flight", &format!("record {}", i)).unwrap();
        }
        // After 3 appends the checkpoint should have fired.
        assert!(dir.path().join(SNAPSHOT_FILE).exists(), "snapshot must exist");
        let wal_len = std::fs::metadata(dir.path().join(WAL_FILE)).unwrap().len();
        assert_eq!(wal_len, 0, "wal.log must be empty after checkpoint");
    }

    #[test]
    fn records_survive_checkpoint_then_restart() {
        let dir = tempdir().unwrap();
        let mut seqs = Vec::new();
        {
            let mut e = open_engine_with_threshold(&dir, 3);
            for i in 0..5u32 {
                seqs.push(e.append("flight", &format!("r{}", i)).unwrap());
            }
        }
        // Re-open — recovery must load snapshot then replay post-checkpoint WAL.
        let mut e2 = open_engine(&dir);
        for seq in seqs {
            assert!(e2.read(seq).is_some(), "record seq={} must survive checkpoint+restart", seq);
        }
    }

    // ── CheckpointManager standalone ─────────────────────────────────────────

    #[test]
    fn checkpoint_manager_fires_exactly_at_threshold() {
        let mut cm = CheckpointManager::new(5);
        for _ in 0..4 {
            assert!(!cm.record_commit());
        }
        assert!(cm.record_commit()); // 5th commit → fires
    }

    #[test]
    fn checkpoint_manager_resets_after_run() {
        let dir = tempdir().unwrap();
        let wal_path = dir.path().join(WAL_FILE);
        File::create(&wal_path).unwrap(); // empty wal
        let mut wal = WalWriter::<RealIoBackend>::open(&wal_path).unwrap();
        let map = RangeMap::new();
        let mut cm = CheckpointManager::new(2);
        cm.record_commit();
        cm.record_commit(); // threshold
        cm.run_checkpoint(&map, &mut wal, dir.path()).unwrap();
        // Counter reset — takes 2 more commits to fire again.
        assert!(!cm.record_commit());
        assert!(cm.record_commit());
    }
}

#[cfg(test)]
mod recovery_report_tests {
    use super::*;
    use crate::io_backend::RealIoBackend;
    use tempfile::tempdir;

    #[test]
    fn recovery_summary_counts_and_tail_is_cut() {
        let sink = crate::blackbox::test_support::capture();
        let dir = tempdir().unwrap();
        let wal_path = dir.path().join(WAL_FILE);
        let master_path = dir.path().join(MASTER_FILE);

        // 3 records, then a checkpoint (snapshot of 3), then 2 committed records.
        {
            let mut engine = StorageEngine::new(dir.path()).unwrap();
            engine.checkpoint = CheckpointManager::new(3);
            for i in 0..5 {
                engine.append("flight", &format!("r{}", i)).unwrap();
            }
        }
        // A crash: one uncommitted entry, then a partial entry at the end.
        {
            let master_len = fs::metadata(&master_path).unwrap().len();
            let mut writer = WalWriter::<RealIoBackend>::open(&wal_path).unwrap();
            writer.append_entry(master_len, b"[6] | [flight] | [pending]\n").unwrap();
            let mut wal = OpenOptions::new().append(true).open(&wal_path).unwrap();
            wal.write_all(&[0xAB; 10]).unwrap();
        }
        let wal_len_with_tail = fs::metadata(&wal_path).unwrap().len();

        let mut engine = StorageEngine::new(dir.path()).unwrap();

        let dir_text = dir.path().display().to_string();
        let summary: Vec<String> = sink
            .records()
            .into_iter()
            .filter(|l| l.contains("storage recovery in") && l.contains(&dir_text))
            .collect();
        let last = summary.last().expect("summary logged");
        assert!(last.contains("snapshot_loaded=true snapshot_entries=3"), "{}", last);
        assert!(last.contains("committed_loaded=2 replayed=1 truncated_tail_discarded=true"), "{}", last);
        assert_eq!(fs::metadata(&wal_path).unwrap().len(), wal_len_with_tail - 10);

        // The replayed record is readable, and the WAL accepts new entries and
        // reopens cleanly because the garbage tail is gone.
        assert!(engine.read(6).unwrap().contains("pending"));
        let seq = engine.append("flight", "after crash").unwrap();
        drop(engine);
        let mut reopened = StorageEngine::new(dir.path()).unwrap();
        assert!(reopened.read(seq).unwrap().contains("after crash"));
    }
}
