use crate::wal_entry::WalEntry;
use crate::wal_error::WalError;
use std::fs::File;
use std::io::{BufReader, Seek, SeekFrom};
use std::path::Path;

/// Reads `WalEntry` records sequentially from `wal.log` during recovery.
///
/// `WalReader` is used only at startup.  It wraps a `BufReader<File>` for
/// efficient sequential reading and delegates entry parsing to
/// `WalEntry::deserialize`.
///
/// # Truncation handling
/// A crash can leave the last entry in an incomplete state.  `WalReader`
/// distinguishes two cases:
///
/// - **Terminal truncation** — the incomplete entry is the last thing in the
///   file (no complete entry follows it).  This is a normal crash artifact.
///   The partial entry is silently discarded with a `log::warn!` and
///   `next_entry` returns `Ok(None)`, allowing recovery to proceed.
///
/// - **Non-terminal truncation** — a valid, complete entry exists *after* the
///   corrupt one.  This indicates mid-file corruption that cannot be safely
///   skipped.  `next_entry` returns `Err(WalError::CorruptEntry { sequence })`
///   and the engine refuses to start (manual intervention required).
pub struct WalReader {
    reader: BufReader<File>,
    /// Cached path, used to open a second read handle for truncation probing.
    path: std::path::PathBuf,
    /// Total file length, cached at open time.
    file_len: u64,
    /// Where a discarded partial entry at the end of the file began.
    discarded_tail_offset: Option<u64>,
}

impl WalReader {
    /// Open `wal.log` at `path` for sequential reading.
    ///
    /// Returns `Err` if the file cannot be opened.
    pub fn open(path: &Path) -> Result<Self, WalError> {
        let mut file = File::open(path)?;
        let file_len = file.seek(SeekFrom::End(0))?;
        file.seek(SeekFrom::Start(0))?;
        Ok(Self {
            reader: BufReader::new(file),
            path: path.to_path_buf(),
            file_len,
            discarded_tail_offset: None,
        })
    }

    /// Byte offset of a partial final entry that `next_entry` discarded, if
    /// any. Everything before it is valid WAL data.
    pub fn discarded_tail_offset(&self) -> Option<u64> {
        self.discarded_tail_offset
    }

    /// Return the next `WalEntry`, or `Ok(None)` when the WAL is exhausted.
    ///
    /// # Errors
    /// - `Err(WalError::CorruptEntry { sequence })` — a non-terminal truncated
    ///   entry was found (a complete entry exists after the corrupt region).
    /// - `Err(WalError::IoError(_))` — an unexpected I/O error.
    pub fn next_entry(&mut self) -> Result<Option<WalEntry>, WalError> {
        let entry_start = self.reader.stream_position()?;

        match WalEntry::deserialize(&mut self.reader) {
            // ── Happy path ───────────────────────────────────────────────────
            Ok(Some(entry)) => Ok(Some(entry)),

            // ── Clean EOF — WAL is fully consumed ────────────────────────────
            Ok(None) => Ok(None),

            // ── Truncated entry ──────────────────────────────────────────────
            Err(WalError::CorruptEntry { sequence }) => {
                // Determine whether this is a terminal or non-terminal
                // truncation by probing the file for a complete entry anywhere
                // after `entry_start`.
                //
                // We open a fresh plain File (not BufReader) to avoid the
                // BufReader's internal buffer interfering with the probe.
                // The probe scans one byte past `entry_start` to try parsing
                // the next possible entry boundary.
                if self.has_entry_after(entry_start)? {
                    // A complete entry exists after the corrupt region.
                    Err(WalError::CorruptEntry { sequence })
                } else {
                    self.discarded_tail_offset = Some(entry_start);
                    // Nothing parseable follows — terminal truncation.
                    log::warn!(
                        "WAL: discarding truncated terminal entry at file offset {} \
                         (seq {}); this is a normal crash artifact.",
                        entry_start,
                        sequence
                    );
                    Ok(None)
                }
            }

            // ── Unexpected I/O error — propagate as-is ───────────────────────
            Err(other) => Err(other),
        }
    }

    /// Return `true` if any complete `WalEntry` can be successfully parsed
    /// starting at any offset strictly after `after_offset`.
    ///
    /// For entries whose 24-byte header is fully on disk, the scan starts at
    /// the declared entry end to avoid false positives from parsing bytes
    /// within the truncated payload region.  For header-truncated entries the
    /// scan starts one byte past `after_offset`.
    ///
    /// `WalEntry::deserialize` enforces a 64 MiB payload cap, so the scan is
    /// safe against corrupt length fields that would otherwise cause OOM.
    fn has_entry_after(&self, after_offset: u64) -> Result<bool, WalError> {
        // Minimum possible entry: 24-byte header + 0-byte payload + 1-byte marker.
        if self.file_len < after_offset + 25 + 1 {
            return Ok(false);
        }

        // Determine the start offset for the scan.
        //
        // If the full 24-byte header is present (bytes available from
        // `after_offset` to EOF >= 24), read the declared `length` field to
        // compute the expected entry end.  Start the probe there so we do not
        // accidentally parse bytes from within the truncated payload region as
        // a valid next entry.
        //
        // Important: we also verify that `declared_length` is within the
        // remaining file bytes.  If `after_offset + 24 + declared_length + 1`
        // is still within the file, those bytes belong to this entry's payload.
        // We start the probe after them.  If `declared_length` is unreasonably
        // large (> MAX_PAYLOAD), `deserialize` will reject it anyway, so we
        // fall back to scanning from `after_offset + 1`.
        let bytes_available = self.file_len.saturating_sub(after_offset);
        let probe_start = if bytes_available >= 24 {
            let mut f = File::open(&self.path)?;
            f.seek(SeekFrom::Start(after_offset + 16))?;
            let mut lbuf = [0u8; 8];
            match std::io::Read::read_exact(&mut f, &mut lbuf) {
                Ok(()) => {
                    let declared_length = u64::from_le_bytes(lbuf);
                    let declared_end = after_offset
                        .saturating_add(24)
                        .saturating_add(declared_length)
                        .saturating_add(1);
                    // Only use this as the probe start if `declared_end` falls
                    // within the file (the truncation is in the payload/marker
                    // region, not in the header).  If `declared_end > file_len`
                    // the payload was truncated — the next entry (if any) must
                    // start after the declared end, but we don't know where.
                    // Fall back to scanning from `after_offset + 1`.
                    if declared_end <= self.file_len {
                        declared_end
                    } else {
                        after_offset + 1
                    }
                }
                Err(_) => after_offset + 1,
            }
        } else {
            after_offset + 1
        };

        if probe_start + 25 > self.file_len {
            return Ok(false);
        }

        let mut probe_file = File::open(&self.path)?;
        let mut scan_offset = probe_start;
        while scan_offset + 25 <= self.file_len {
            probe_file.seek(SeekFrom::Start(scan_offset))?;
            let mut probe = std::io::BufReader::new(&mut probe_file);
            match WalEntry::deserialize(&mut probe) {
                Ok(Some(_)) => return Ok(true),
                Ok(None) => return Ok(false),
                Err(_) => {}
            }
            scan_offset += 1;
        }

        Ok(false)
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wal_entry::WalEntry;
    use crate::wal_writer::WalWriter;
    use crate::io_backend::RealIoBackend;
    use tempfile::tempdir;

    // ── Helpers ───────────────────────────────────────────────────────────────

    /// Write `n` committed entries to a WAL file and return the path.
    fn write_committed_entries(dir: &tempfile::TempDir, n: u64) -> std::path::PathBuf {
        let path = dir.path().join("wal.log");
        let mut w = WalWriter::<RealIoBackend>::open(&path).unwrap();
        let mut offset = 0u64;
        for i in 0..n {
            let payload = format!("entry-{}", i);
            let (seq, wal_off) = w.append_entry(offset, payload.as_bytes()).unwrap();
            w.commit_entry(seq, wal_off).unwrap();
            offset += payload.len() as u64;
        }
        path
    }

    // ── Unit tests ────────────────────────────────────────────────────────────

    #[test]
    fn empty_wal_returns_none_immediately() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("wal.log");
        std::fs::File::create(&path).unwrap(); // empty file

        let mut reader = WalReader::open(&path).unwrap();
        assert!(reader.next_entry().unwrap().is_none());
    }

    #[test]
    fn reads_all_entries_in_order() {
        let dir = tempdir().unwrap();
        let path = write_committed_entries(&dir, 3);

        let mut reader = WalReader::open(&path).unwrap();
        for expected_seq in 1u64..=3 {
            let entry = reader.next_entry().unwrap().unwrap();
            assert_eq!(entry.seq, expected_seq);
            assert!(entry.committed);
        }
        assert!(reader.next_entry().unwrap().is_none());
    }

    #[test]
    fn reads_mix_of_committed_and_pending_entries() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("wal.log");

        // Write 3 entries: commit 1 and 3, leave 2 pending.
        let mut w = WalWriter::<RealIoBackend>::open(&path).unwrap();
        let (s1, o1) = w.append_entry(0, b"first").unwrap();
        let (_s2, _o2) = w.append_entry(5, b"second").unwrap();
        let (s3, o3) = w.append_entry(11, b"third").unwrap();
        w.commit_entry(s1, o1).unwrap();
        w.commit_entry(s3, o3).unwrap();

        let mut reader = WalReader::open(&path).unwrap();
        let e1 = reader.next_entry().unwrap().unwrap();
        let e2 = reader.next_entry().unwrap().unwrap();
        let e3 = reader.next_entry().unwrap().unwrap();
        assert!(reader.next_entry().unwrap().is_none());

        assert_eq!(e1.seq, 1); assert!(e1.committed);
        assert_eq!(e2.seq, 2); assert!(!e2.committed);
        assert_eq!(e3.seq, 3); assert!(e3.committed);
    }

    #[test]
    fn terminal_truncation_is_silently_discarded() {
        let dir = tempdir().unwrap();
        let path = write_committed_entries(&dir, 3);

        // Truncate the file mid-way through the last entry (remove last 5 bytes).
        let full_len = std::fs::metadata(&path).unwrap().len();
        {
            let f = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
            f.set_len(full_len - 5).unwrap();
        }

        let mut reader = WalReader::open(&path).unwrap();
        assert_eq!(reader.next_entry().unwrap().unwrap().seq, 1);
        assert_eq!(reader.next_entry().unwrap().unwrap().seq, 2);
        // Entry 3 is truncated (terminal) — silently discarded.
        assert!(reader.next_entry().unwrap().is_none());
    }

    #[test]
    fn non_terminal_truncation_returns_corrupt_entry_error() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("wal.log");

        // Build the file manually:
        //   Entry 1: complete, committed  (seq=1, payload="first", 30 bytes)
        //   Entry 2: partial header only  (18 bytes — seq+offset present, length missing)
        //   Entry 3: complete, committed  (seq=3, payload="third", 30 bytes)
        //
        // Entry 3 follows entry 2's truncated region → non-terminal.

        let mut buf: Vec<u8> = Vec::new();

        // Entry 1 — complete (30 bytes: 25 + 5).
        let mut e1 = WalEntry::new(1, 0, b"first".to_vec());
        e1.committed = true;
        e1.serialize(&mut buf).unwrap();

        // Entry 2 — 18-byte partial header.
        // seq(8) + offset(8) + 2 junk bytes of the length field.
        buf.extend_from_slice(&2u64.to_le_bytes()); // seq=2
        buf.extend_from_slice(&5u64.to_le_bytes()); // offset=5
        buf.extend_from_slice(&[0xAB, 0xCD]);        // 2 of 8 length bytes

        // Entry 3 — complete (30 bytes: 25 + 5).
        let mut e3 = WalEntry::new(3, 11, b"third".to_vec());
        e3.committed = true;
        e3.serialize(&mut buf).unwrap();

        std::fs::write(&path, &buf).unwrap();

        let mut reader = WalReader::open(&path).unwrap();

        // Entry 1 reads fine.
        assert_eq!(reader.next_entry().unwrap().unwrap().seq, 1);

        // Entry 2 is truncated and non-terminal → must return CorruptEntry.
        let err = reader.next_entry().unwrap_err();
        assert!(
            matches!(err, WalError::CorruptEntry { .. }),
            "expected CorruptEntry, got {:?}",
            err
        );
    }

    #[test]
    fn payloads_are_preserved_correctly() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("wal.log");

        let payloads: &[&[u8]] = &[b"alpha", b"beta", b"gamma delta"];
        let mut w = WalWriter::<RealIoBackend>::open(&path).unwrap();
        let mut offset = 0u64;
        for p in payloads {
            let (seq, wal_off) = w.append_entry(offset, p).unwrap();
            w.commit_entry(seq, wal_off).unwrap();
            offset += p.len() as u64;
        }
        drop(w);

        let mut reader = WalReader::open(&path).unwrap();
        for expected_payload in payloads {
            let entry = reader.next_entry().unwrap().unwrap();
            assert_eq!(&entry.payload, expected_payload);
        }
        assert!(reader.next_entry().unwrap().is_none());
    }
}
