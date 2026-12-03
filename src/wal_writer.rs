use crate::io_backend::{IoBackend, RealIoBackend};
use crate::wal_entry::WalEntry;
use crate::wal_error::WalError;
use std::io::SeekFrom;
use std::path::Path;

/// Writes new entries to `wal.log` and flips commit markers once the
/// corresponding `master.dat` write is confirmed durable.
///
/// # Two file handles
/// An `O_APPEND` handle (`append_backend`) is used for all new entry writes —
/// the OS guarantees atomic positioning at the end on every write.
/// A second read-write handle (`rw_backend`) is used by `commit_entry` to
/// seek back to the marker byte of a previously written entry and overwrite it
/// with `0xFF`.  Keeping them separate avoids fighting the append-mode
/// positioning rules.
///
/// # Sequence numbers
/// `next_seq` is monotonically increasing.  On `open`, `WalWriter` scans the
/// existing WAL via `WalEntry::deserialize` to find the highest committed
/// sequence number, then sets `next_seq = max_seq + 1`.  This ensures sequence
/// numbers are never reused across restarts.
pub struct WalWriter<B: IoBackend = RealIoBackend> {
    /// Append-mode handle — used only for writing new entries.
    append_backend: B,
    /// Read-write handle — used only for seek-and-overwrite of commit markers.
    rw_backend: B,
    /// The sequence number that will be assigned to the next new entry.
    pub next_seq: u64,
}

impl<B: IoBackend> WalWriter<B> {
    /// Open `wal.log` at `path`, scan existing entries to determine
    /// `next_seq`, and return a ready-to-use `WalWriter`.
    ///
    /// If the file does not exist it is created.  If the file contains
    /// existing entries, `next_seq` is set to `max(seq) + 1`; otherwise it
    /// starts at 1.
    pub fn open(path: &Path) -> Result<Self, WalError> {
        // Open append handle (creates file if missing).
        let append_backend = B::open_append(path)?;
        // Open read-write handle on the same file for commit seeks.
        let mut rw_backend = B::open_readwrite(path)?;

        // Scan existing entries to find the highest seq already in the log.
        let next_seq = scan_max_seq(&mut rw_backend)? + 1;

        Ok(Self {
            append_backend,
            rw_backend,
            next_seq,
        })
    }

    /// Write a new, uncommitted (`0x00`) entry for `(offset, payload)` to the
    /// WAL, call `fsync`, and return `(seq, wal_file_offset)`.
    ///
    /// `wal_file_offset` is the byte position at which the entry begins in
    /// `wal.log`.  The caller must pass it to `commit_entry` after the
    /// corresponding `master.dat` write succeeds.
    ///
    /// # Errors
    /// Returns `Err` (without touching `master.dat`) if either the write or
    /// the `fsync` on `wal.log` fails (Requirement 2.3).
    pub fn append_entry(
        &mut self,
        offset: u64,
        payload: &[u8],
    ) -> Result<(u64, u64), WalError> {
        let seq = self.next_seq;
        let entry = WalEntry::new(seq, offset, payload.to_vec());

        // Find out where this entry will land before writing (append mode
        // always places it at the current end of file).
        let wal_file_offset = self.rw_backend.file_len()?;

        // Serialize and append.
        let mut buf = Vec::with_capacity(25 + payload.len());
        entry.serialize(&mut buf)?;
        self.append_backend.write_all(&buf)?;

        // Flush to durable storage before returning to the caller.
        self.append_backend.fsync()?;

        self.next_seq += 1;
        Ok((seq, wal_file_offset))
    }

    /// Overwrite the commit-marker byte of the entry that starts at
    /// `entry_file_offset` with `0xFF`, then call `fsync`.
    ///
    /// `seq` is used only for constructing a meaningful error if the seek
    /// fails.  `entry_file_offset` must be the value returned by the
    /// corresponding `append_entry` call.
    ///
    /// # Errors
    /// Returns `Err` if the seek, write, or `fsync` fails.  The caller should
    /// treat a failure here as a recoverable condition: on next startup,
    /// recovery will find the entry still marked `0x00` and replay it.
    pub fn commit_entry(&mut self, seq: u64, entry_file_offset: u64) -> Result<(), WalError> {
        // We need the payload length to calculate the marker offset.  Rather
        // than storing it separately, derive it from `next_seq` and the
        // on-disk entry.  Since we just wrote this entry and hold `seq`, we
        // can seek to `entry_file_offset`, read the length field (bytes 16–24),
        // then seek to the marker byte.
        let length = read_length_at(&mut self.rw_backend, entry_file_offset, seq)?;

        let marker_offset = WalEntry::marker_file_offset(entry_file_offset, length);
        self.rw_backend.seek(SeekFrom::Start(marker_offset))?;
        self.rw_backend.write_all(&[0xFF])?;
        self.rw_backend.fsync()?;

        Ok(())
    }
}

// ── Internal helpers ──────────────────────────────────────────────────────────

/// Scan the WAL from the beginning and return the highest `seq` found.
/// Returns 0 if the file is empty or contains no complete entries.
fn scan_max_seq<B: IoBackend>(backend: &mut B) -> Result<u64, WalError> {
    backend.seek(SeekFrom::Start(0))?;

    // We read through the file by using a cursor over what we read.  Since
    // IoBackend exposes `read_exact` and `seek`, we iterate manually.
    let mut max_seq: u64 = 0;

    loop {
        // Try to read a full entry header (24 bytes).
        let mut header = [0u8; 24];
        match read_exact_silent(backend, &mut header) {
            Ok(false) => break, // clean EOF
            Ok(true) => {}
            Err(e) => return Err(e),
        }

        let seq = u64::from_le_bytes(header[0..8].try_into().unwrap());
        let length = u64::from_le_bytes(header[16..24].try_into().unwrap());

        // Skip payload bytes + 1 marker byte.
        backend.seek(SeekFrom::Current((length + 1) as i64))?;

        if seq > max_seq {
            max_seq = seq;
        }
    }

    Ok(max_seq)
}

/// Read the 8-byte `length` field from the entry header at `entry_file_offset`
/// (bytes 16–24 of the entry).
fn read_length_at<B: IoBackend>(
    backend: &mut B,
    entry_file_offset: u64,
    seq: u64,
) -> Result<u64, WalError> {
    // The length field is at offset 16 within the entry header.
    backend.seek(SeekFrom::Start(entry_file_offset + 16))?;
    let mut buf = [0u8; 8];
    backend.read_exact(&mut buf).map_err(|e| {
        if e.kind() == std::io::ErrorKind::UnexpectedEof {
            WalError::CorruptEntry { sequence: seq }
        } else {
            WalError::IoError(e)
        }
    })?;
    Ok(u64::from_le_bytes(buf))
}

/// Try to fill `buf` exactly.  Returns `Ok(true)` on success, `Ok(false)` on
/// a clean EOF (zero bytes read on the first byte), or `Err` for any other
/// error.
fn read_exact_silent<B: IoBackend>(
    backend: &mut B,
    buf: &mut [u8],
) -> Result<bool, WalError> {
    // Attempt to read the first byte to distinguish clean EOF from truncation.
    let mut first = [0u8; 1];
    match backend.read_exact(&mut first[..]) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(false),
        Err(e) => return Err(WalError::IoError(e)),
    }
    buf[0] = first[0];
    if buf.len() > 1 {
        backend.read_exact(&mut buf[1..]).map_err(WalError::IoError)?;
    }
    Ok(true)
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wal_entry::WalEntry;
    use tempfile::tempdir;

    // Helper: open a WalWriter backed by RealIoBackend in a temp directory.
    fn new_writer(dir: &tempfile::TempDir) -> WalWriter<RealIoBackend> {
        let path = dir.path().join("wal.log");
        WalWriter::<RealIoBackend>::open(&path).expect("open WalWriter")
    }

    #[test]
    fn open_creates_wal_log_if_missing() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("wal.log");
        assert!(!path.exists());
        let _w = WalWriter::<RealIoBackend>::open(&path).expect("open");
        assert!(path.exists());
    }

    #[test]
    fn next_seq_starts_at_one_on_empty_file() {
        let dir = tempdir().unwrap();
        let w = new_writer(&dir);
        assert_eq!(w.next_seq, 1);
    }

    #[test]
    fn append_entry_returns_incrementing_seq() {
        let dir = tempdir().unwrap();
        let mut w = new_writer(&dir);

        let (seq1, _) = w.append_entry(0, b"first").unwrap();
        let (seq2, _) = w.append_entry(5, b"second").unwrap();
        let (seq3, _) = w.append_entry(11, b"third").unwrap();

        assert_eq!(seq1, 1);
        assert_eq!(seq2, 2);
        assert_eq!(seq3, 3);
    }

    #[test]
    fn append_entry_wal_file_offset_advances_correctly() {
        let dir = tempdir().unwrap();
        let mut w = new_writer(&dir);

        // First entry starts at 0.
        let (_, off1) = w.append_entry(0, b"hello").unwrap(); // payload=5 → entry=30 bytes
        // Second entry starts at 30.
        let (_, off2) = w.append_entry(5, b"world!!").unwrap(); // payload=7 → entry=32 bytes
        // Third entry starts at 62.
        let (_, off3) = w.append_entry(12, b"!").unwrap();

        assert_eq!(off1, 0);
        assert_eq!(off2, 30); // 25 + 5
        assert_eq!(off3, 62); // 25 + 5 + 25 + 7
    }

    #[test]
    fn appended_entry_has_pending_marker_before_commit() {
        let dir = tempdir().unwrap();
        let mut w = new_writer(&dir);
        let path = dir.path().join("wal.log");

        let (_seq, _off) = w.append_entry(0, b"payload").unwrap();

        // Read the last byte (commit marker) of the written entry.
        let data = std::fs::read(&path).unwrap();
        assert_eq!(*data.last().unwrap(), 0x00, "marker must be 0x00 before commit");
    }

    #[test]
    fn commit_entry_flips_marker_to_ff() {
        let dir = tempdir().unwrap();
        let mut w = new_writer(&dir);
        let path = dir.path().join("wal.log");

        let (seq, wal_off) = w.append_entry(0, b"payload").unwrap();
        w.commit_entry(seq, wal_off).unwrap();

        let data = std::fs::read(&path).unwrap();
        assert_eq!(*data.last().unwrap(), 0xFF, "marker must be 0xFF after commit");
    }

    #[test]
    fn commit_entry_does_not_corrupt_payload() {
        let dir = tempdir().unwrap();
        let mut w = new_writer(&dir);
        let path = dir.path().join("wal.log");

        let payload = b"important data";
        let (seq, wal_off) = w.append_entry(0, payload).unwrap();
        w.commit_entry(seq, wal_off).unwrap();

        // Deserialize the entry and check it round-trips correctly.
        let data = std::fs::read(&path).unwrap();
        let mut cursor = std::io::Cursor::new(data);
        let entry = WalEntry::deserialize(&mut cursor).unwrap().unwrap();

        assert_eq!(entry.payload, payload);
        assert_eq!(entry.seq, seq);
        assert!(entry.committed);
    }

    #[test]
    fn multiple_entries_all_committed_correctly() {
        let dir = tempdir().unwrap();
        let mut w = new_writer(&dir);
        let path = dir.path().join("wal.log");

        let payloads: &[&[u8]] = &[b"alpha", b"beta", b"gamma"];
        let mut pending: Vec<(u64, u64)> = Vec::new();

        let mut offset = 0u64;
        for p in payloads {
            let (seq, wal_off) = w.append_entry(offset, p).unwrap();
            pending.push((seq, wal_off));
            offset += p.len() as u64;
        }

        // Commit all entries.
        for (seq, wal_off) in pending {
            w.commit_entry(seq, wal_off).unwrap();
        }

        // Read all entries back and verify all are committed.
        let data = std::fs::read(&path).unwrap();
        let mut cursor = std::io::Cursor::new(data);
        for expected_payload in payloads {
            let entry = WalEntry::deserialize(&mut cursor).unwrap().unwrap();
            assert!(entry.committed, "entry {} should be committed", entry.seq);
            assert_eq!(&entry.payload, expected_payload);
        }
        // No more entries.
        assert!(WalEntry::deserialize(&mut cursor).unwrap().is_none());
    }

    #[test]
    fn reopen_resumes_seq_after_last_committed() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("wal.log");

        // Write and commit 3 entries, then drop the writer.
        {
            let mut w = WalWriter::<RealIoBackend>::open(&path).unwrap();
            for i in 0..3u64 {
                let (seq, off) = w.append_entry(i * 10, b"data").unwrap();
                w.commit_entry(seq, off).unwrap();
            }
        }

        // Re-open: next_seq must be 4 (max seq was 3).
        let w2 = WalWriter::<RealIoBackend>::open(&path).unwrap();
        assert_eq!(w2.next_seq, 4);
    }
}
