use crate::wal_error::WalError;
use std::collections::BTreeMap;
use std::io::{Read, Write};

/// One entry in the in-memory range map.
///
/// Records the byte position and length of a committed record in `master.dat`.
#[derive(Debug, Clone, PartialEq)]
pub struct RangeMapEntry {
    /// Byte offset in `master.dat` where the record begins.
    pub offset: u64,
    /// Length of the record in bytes.
    pub length: u64,
}

/// Maps WAL sequence numbers to their byte ranges in `master.dat`.
///
/// Keyed by `seq` (u64) so entries are always in insertion order, which is
/// required for deterministic snapshot serialization and recovery replay.
pub type RangeMap = BTreeMap<u64, RangeMapEntry>;

// ── Snapshot serialization ────────────────────────────────────────────────────

/// Serialize the entire range map to `writer` using the fixed binary snapshot
/// format.
///
/// # Snapshot binary layout
/// ```text
///  Offset        Size  Field
///  ────────────  ────  ──────────────────────────────────────────
///  0             8     last_seq  (u64, little-endian)
///  8             8     entry_count N  (u64, little-endian)
///  16 + i*24     8     seq of entry i  (u64, LE)
///  24 + i*24     8     offset of entry i  (u64, LE)
///  32 + i*24     8     length of entry i  (u64, LE)
/// ```
///
/// Fixed-width, no external encoding crate required.
pub fn serialize_snapshot(
    map: &RangeMap,
    last_seq: u64,
    writer: &mut impl Write,
) -> Result<(), WalError> {
    writer.write_all(&last_seq.to_le_bytes())?;
    writer.write_all(&(map.len() as u64).to_le_bytes())?;
    for (&seq, entry) in map {
        writer.write_all(&seq.to_le_bytes())?;
        writer.write_all(&entry.offset.to_le_bytes())?;
        writer.write_all(&entry.length.to_le_bytes())?;
    }
    Ok(())
}

/// Deserialize a snapshot from `reader`.
///
/// Returns `(last_seq, RangeMap)`.
///
/// # Errors
/// - `WalError::IoError` if the reader returns an unexpected I/O error.
/// - `WalError::RecoveryFailed` if the snapshot is structurally invalid (e.g.
///   the entry count claims more entries than the remaining bytes can hold).
pub fn deserialize_snapshot(reader: &mut impl Read) -> Result<(u64, RangeMap), WalError> {
    let last_seq = read_u64(reader)?;
    let count = read_u64(reader)?;

    // Sanity cap: a snapshot with more than 100 million entries is almost
    // certainly corrupt.
    const MAX_ENTRIES: u64 = 100_000_000;
    if count > MAX_ENTRIES {
        return Err(WalError::RecoveryFailed);
    }

    let mut map = RangeMap::new();
    for _ in 0..count {
        let seq = read_u64(reader)?;
        let offset = read_u64(reader)?;
        let length = read_u64(reader)?;
        map.insert(seq, RangeMapEntry { offset, length });
    }

    Ok((last_seq, map))
}

// ── Internal helpers ──────────────────────────────────────────────────────────

fn read_u64(reader: &mut impl Read) -> Result<u64, WalError> {
    let mut buf = [0u8; 8];
    reader.read_exact(&mut buf).map_err(|e| {
        if e.kind() == std::io::ErrorKind::UnexpectedEof {
            WalError::RecoveryFailed
        } else {
            WalError::IoError(e)
        }
    })?;
    Ok(u64::from_le_bytes(buf))
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn make_map(entries: &[(u64, u64, u64)]) -> RangeMap {
        let mut m = RangeMap::new();
        for &(seq, offset, length) in entries {
            m.insert(seq, RangeMapEntry { offset, length });
        }
        m
    }

    #[test]
    fn empty_map_round_trips() {
        let map = RangeMap::new();
        let mut buf = Vec::new();
        serialize_snapshot(&map, 0, &mut buf).unwrap();

        let mut cursor = Cursor::new(buf);
        let (last_seq, recovered) = deserialize_snapshot(&mut cursor).unwrap();

        assert_eq!(last_seq, 0);
        assert!(recovered.is_empty());
    }

    #[test]
    fn non_empty_map_round_trips() {
        let map = make_map(&[(1, 0, 10), (2, 10, 20), (3, 30, 5)]);
        let last_seq = 3u64;

        let mut buf = Vec::new();
        serialize_snapshot(&map, last_seq, &mut buf).unwrap();

        let mut cursor = Cursor::new(buf);
        let (recovered_seq, recovered_map) = deserialize_snapshot(&mut cursor).unwrap();

        assert_eq!(recovered_seq, last_seq);
        assert_eq!(recovered_map, map);
    }

    #[test]
    fn entries_preserve_btree_order() {
        // Insert in non-sequential order; BTreeMap must return them sorted by seq.
        let mut map = RangeMap::new();
        map.insert(5, RangeMapEntry { offset: 50, length: 5 });
        map.insert(1, RangeMapEntry { offset: 0,  length: 10 });
        map.insert(3, RangeMapEntry { offset: 20, length: 15 });

        let mut buf = Vec::new();
        serialize_snapshot(&map, 5, &mut buf).unwrap();

        let mut cursor = Cursor::new(buf);
        let (_, recovered) = deserialize_snapshot(&mut cursor).unwrap();

        let seqs: Vec<u64> = recovered.keys().copied().collect();
        assert_eq!(seqs, vec![1, 3, 5]);
    }

    #[test]
    fn snapshot_binary_size_is_correct() {
        // Header: 8 (last_seq) + 8 (count) = 16 bytes.
        // Each entry: 3 × 8 = 24 bytes.
        let map = make_map(&[(1, 0, 10), (2, 10, 5)]);
        let mut buf = Vec::new();
        serialize_snapshot(&map, 2, &mut buf).unwrap();
        assert_eq!(buf.len(), 16 + 2 * 24);
    }

    #[test]
    fn truncated_snapshot_returns_recovery_failed() {
        let map = make_map(&[(1, 0, 10), (2, 10, 5)]);
        let mut buf = Vec::new();
        serialize_snapshot(&map, 2, &mut buf).unwrap();

        // Truncate so only the header survives (drop all entry bytes).
        buf.truncate(16);
        let mut cursor = Cursor::new(buf);
        let err = deserialize_snapshot(&mut cursor).unwrap_err();
        assert!(matches!(err, WalError::RecoveryFailed));
    }

    #[test]
    fn large_count_field_returns_recovery_failed() {
        // Craft a snapshot with an absurdly large entry count.
        let mut buf = Vec::new();
        buf.extend_from_slice(&0u64.to_le_bytes()); // last_seq
        buf.extend_from_slice(&(200_000_000u64).to_le_bytes()); // count > MAX_ENTRIES

        let mut cursor = Cursor::new(buf);
        let err = deserialize_snapshot(&mut cursor).unwrap_err();
        assert!(matches!(err, WalError::RecoveryFailed));
    }

    #[test]
    fn last_seq_survives_round_trip() {
        let map = make_map(&[(42, 100, 8)]);
        let mut buf = Vec::new();
        serialize_snapshot(&map, 42, &mut buf).unwrap();

        let mut cursor = Cursor::new(buf);
        let (last_seq, _) = deserialize_snapshot(&mut cursor).unwrap();
        assert_eq!(last_seq, 42);
    }
}
