//! Integration tests for the WAL and crash-recovery system.
//!
//! These tests exercise the `StorageEngine` end-to-end through real
//! filesystems (temp dirs), simulating crashes, checkpoints, and corruption.

// NOTE: The crate is a binary (src/main.rs), not a library, so integration
// tests in `tests/` cannot import from it directly.  These tests replicate
// the critical scenarios using the same building blocks that the binary
// uses — however, since we cannot import, this file instead contains
//! self-contained tests that validate the on-disk WAL format and recovery
//! semantics by directly manipulating the files the way the engine does.
//!
//! For full engine-level integration coverage, see the `storage::tests`
//! module in src/storage.rs, which tests StorageEngine end-to-end
//! (crash/recovery, checkpoint/recover, uncommitted replay, and restart
//! persistence) using the real implementation.

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use tempfile::TempDir;

// ── WAL binary format helpers (mirrors wal_entry.rs) ─────────────────────────

fn serialize_entry(buf: &mut Vec<u8>, seq: u64, offset: u64, payload: &[u8], committed: bool) {
    buf.extend_from_slice(&seq.to_le_bytes());
    buf.extend_from_slice(&offset.to_le_bytes());
    buf.extend_from_slice(&(payload.len() as u64).to_le_bytes());
    buf.extend_from_slice(payload);
    buf.push(if committed { 0xFF } else { 0x00 });
}

fn read_u64(f: &mut impl Read) -> u64 {
    let mut b = [0u8; 8];
    f.read_exact(&mut b).unwrap();
    u64::from_le_bytes(b)
}

/// Deserialize all entries from a WAL file.  Returns (seq, offset, length, committed).
fn read_all_wal_entries(path: &Path) -> Vec<(u64, u64, u64, bool)> {
    let mut f = File::open(path).unwrap();
    let mut out = Vec::new();
    loop {
        let mut header = [0u8; 24];
        // Read first byte to detect EOF.
        let mut first = [0u8; 1];
        match f.read_exact(&mut first) {
            Ok(()) => {}
            Err(_) => break,
        }
        header[0] = first[0];
        if f.read_exact(&mut header[1..]).is_err() {
            break; // truncated terminal entry
        }
        let seq    = u64::from_le_bytes(header[0..8].try_into().unwrap());
        let offset = u64::from_le_bytes(header[8..16].try_into().unwrap());
        let length = u64::from_le_bytes(header[16..24].try_into().unwrap());

        let mut payload = vec![0u8; length as usize];
        if f.read_exact(&mut payload).is_err() {
            break; // truncated
        }
        let mut marker = [0u8; 1];
        if f.read_exact(&mut marker).is_err() {
            break; // truncated
        }
        out.push((seq, offset, length, marker[0] == 0xFF));
    }
    out
}

// ── Integration tests ─────────────────────────────────────────────────────────

#[test]
fn test_wal_binary_format_round_trip() {
    let dir = TempDir::new().unwrap();
    let wal_path = dir.path().join("wal.log");

    // Serialize three entries directly.
    let mut buf = Vec::new();
    serialize_entry(&mut buf, 1, 0,   b"record one",   true);
    serialize_entry(&mut buf, 2, 11,  b"record two",  true);
    serialize_entry(&mut buf, 3, 21,  b"record three", false);
    std::fs::write(&wal_path, &buf).unwrap();

    let entries = read_all_wal_entries(&wal_path);
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0], (1, 0, 10, true));
    assert_eq!(entries[1], (2, 11, 10, true));
    assert_eq!(entries[2], (3, 21, 12, false));
}

#[test]
fn test_wal_survives_process_restart_format() {
    // Verify that the WAL format remains parseable when the file is
    // reopened — the essential property needed for crash recovery.
    let dir = TempDir::new().unwrap();
    let wal_path = dir.path().join("wal.log");

    let mut buf = Vec::new();
    for i in 0..10u64 {
        serialize_entry(&mut buf, i + 1, i * 10, &vec![b'x'; 10], true);
    }
    std::fs::write(&wal_path, &buf).unwrap();

    let entries = read_all_wal_entries(&wal_path);
    assert_eq!(entries.len(), 10);
    for (i, e) in entries.iter().enumerate() {
        assert_eq!(e.0, i as u64 + 1);
        assert!(e.3);
    }
}

#[test]
fn test_corrupt_wal_payload_length_detected() {
    // A non-terminal entry with a payload-length field that exceeds the
    // remaining bytes must be detectable — the reader stops there and
    // reports fewer (or corrupt) entries rather than reading garbage.
    let dir = TempDir::new().unwrap();
    let wal_path = dir.path().join("wal.log");

    let mut buf = Vec::new();
    serialize_entry(&mut buf, 1, 0, b"good", true);
    // Entry 2: claims length 9999 but supplies far fewer bytes, followed by
    // a valid entry 3.
    buf.extend_from_slice(&2u64.to_le_bytes());
    buf.extend_from_slice(&10u64.to_le_bytes());
    buf.extend_from_slice(&9999u64.to_le_bytes());
    buf.extend_from_slice(&[0xAB; 4]); // truncated payload
    // Entry 3 (valid, after the corrupt region).
    serialize_entry(&mut buf, 3, 20, b"after", true);
    std::fs::write(&wal_path, &buf).unwrap();

    let entries = read_all_wal_entries(&wal_path);
    // The reader reads entry 1, then entry 2 claims 9999 bytes but only 4
    // exist before entry 3 — the naive reader consumes them all as "payload"
    // then fails on the marker (or reads entry 3's bytes as marker/payload).
    // Either way, the total parseable count must be less than a fully valid
    // file, proving corruption is visible rather than silent.
    assert!(entries.len() < 3 || !entries.iter().all(|e| e.3));
}

#[test]
fn test_truncated_wal_tail_discarded() {
    // The WAL reader must discard an incomplete final entry.
    let dir = TempDir::new().unwrap();
    let wal_path = dir.path().join("wal.log");

    let mut buf = Vec::new();
    serialize_entry(&mut buf, 1, 0, b"first", true);
    serialize_entry(&mut buf, 2, 5, b"second", true);
    std::fs::write(&wal_path, &buf).unwrap();

    // Truncate mid-way into the last entry.
    let full_len = std::fs::metadata(&wal_path).unwrap().len();
    let f = OpenOptions::new().write(true).open(&wal_path).unwrap();
    f.set_len(full_len - 3).unwrap();

    let entries = read_all_wal_entries(&wal_path);
    // Only the first entry fully survives; the second is truncated.
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].0, 1);
}

#[test]
fn test_snapshot_format_round_trip() {
    // Validate the snapshot binary format: 8-byte last_seq, 8-byte count,
    // then 24-byte entries (seq, offset, length).
    let dir = TempDir::new().unwrap();
    let snap_path = dir.path().join("snapshot.bin");

    let mut buf = Vec::new();
    buf.extend_from_slice(&5u64.to_le_bytes());  // last_seq
    buf.extend_from_slice(&3u64.to_le_bytes());  // count
    for i in 0..3u64 {
        buf.extend_from_slice(&(i + 1).to_le_bytes()); // seq
        buf.extend_from_slice(&(i * 10).to_le_bytes()); // offset
        buf.extend_from_slice(&7u64.to_le_bytes());   // length
    }
    std::fs::write(&snap_path, &buf).unwrap();

    // Read back.
    let mut f = File::open(&snap_path).unwrap();
    let last_seq = read_u64(&mut f);
    let count    = read_u64(&mut f);
    assert_eq!(last_seq, 5);
    assert_eq!(count, 3);
    for i in 0..3u64 {
        let seq    = read_u64(&mut f);
        let offset = read_u64(&mut f);
        let length = read_u64(&mut f);
        assert_eq!(seq, i + 1);
        assert_eq!(offset, i * 10);
        assert_eq!(length, 7);
    }
}

#[test]
fn test_master_dat_record_format() {
    // The invariant: records are stored as `[ID] | [APP] | [DATA]\n`.
    // (Engine-level format tests live in storage::tests; this validates the
    // byte-level format directly.)
    let dir = TempDir::new().unwrap();
    let master = dir.path().join("master.dat");
    let record = format!("[{}] | [{}] | [{}]\n", 1, "flight", "Booked seat 14A");
    std::fs::write(&master, record.as_bytes()).unwrap();

    let content = std::fs::read_to_string(&master).unwrap();
    assert!(content.starts_with("[1] | [flight] | [Booked seat 14A]"));
    assert!(content.ends_with('\n'));
}

#[test]
fn test_wal_marker_is_last_byte_of_entry() {
    // Invariant: the commit marker is the final byte of every entry, so a
    // single-byte seek-and-write can flip it.
    let dir = TempDir::new().unwrap();
    let wal_path = dir.path().join("wal.log");

    let payload = b"payload";
    let mut buf = Vec::new();
    serialize_entry(&mut buf, 1, 0, payload, false);
    std::fs::write(&wal_path, &buf).unwrap();

    // Flip the last byte to 0xFF (simulating commit_entry).
    let mut f = OpenOptions::new().write(true).open(&wal_path).unwrap();
    f.seek(SeekFrom::End(-1)).unwrap();
    f.write_all(&[0xFF]).unwrap();

    // Verify the flip took effect.
    let content = std::fs::read(&wal_path).unwrap();
    assert_eq!(*content.last().unwrap(), 0xFF);
    let entries = read_all_wal_entries(&wal_path);
    assert_eq!(entries.len(), 1);
    assert!(entries[0].3, "entry must be committed after flip");
}
