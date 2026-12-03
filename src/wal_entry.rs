use crate::wal_error::WalError;
use std::io::{ErrorKind, Read, Write};

// Commit marker sentinel values written to disk.
const MARKER_PENDING: u8 = 0x00;
const MARKER_COMMITTED: u8 = 0xFF;

/// The fixed-size header is 3 × u64 = 24 bytes, followed by `length` payload
/// bytes, then 1 commit-marker byte.  Total on-disk size: 25 + length bytes.
const HEADER_SIZE: usize = 24; // seq(8) + offset(8) + length(8)

/// One record in `wal.log`.
///
/// # On-disk layout
/// ```text
///  Offset  Size  Field
///  ──────  ────  ──────────────────────────────────────
///       0     8  seq    (u64, little-endian)
///       8     8  offset (u64, little-endian)
///      16     8  length (u64, little-endian)
///      24     N  payload bytes  (N == length)
///    24+N     1  commit marker  (0x00 pending | 0xFF committed)
/// ```
///
/// The commit marker is the **last** byte so it can be overwritten with a
/// single-byte seek-and-write after `master.dat` is durable, without touching
/// any other part of the entry.
///
/// # Invariant
/// `self.length` always equals `self.payload.len() as u64`.  `WalEntry::new`
/// and `WalEntry::deserialize` both enforce this.
#[derive(Debug, Clone, PartialEq)]
pub struct WalEntry {
    /// Monotonically increasing sequence number assigned by `WalWriter`.
    pub seq: u64,
    /// Byte offset in `master.dat` where this entry's payload is (or will be)
    /// written.
    pub offset: u64,
    /// Length of `payload` in bytes.  Always equals `payload.len()`.
    ///
    /// Stored explicitly in the header so the reader can allocate the right
    /// buffer and detect truncation before reading payload bytes.
    pub length: u64,
    /// Raw record bytes to be written to `master.dat`.
    pub payload: Vec<u8>,
    /// `false` → marker byte `0x00` (pending); `true` → marker byte `0xFF`
    /// (committed).
    pub committed: bool,
}

impl WalEntry {
    /// Create a new, uncommitted entry.  `length` is derived from `payload`.
    pub fn new(seq: u64, offset: u64, payload: Vec<u8>) -> Self {
        let length = payload.len() as u64;
        Self {
            seq,
            offset,
            length,
            payload,
            committed: false,
        }
    }

    /// Serialize the entry to `writer` using the fixed binary format.
    ///
    /// The commit marker is written as `0x00` (pending) or `0xFF` (committed)
    /// according to `self.committed`.
    pub fn serialize(&self, writer: &mut impl Write) -> Result<(), WalError> {
        writer.write_all(&self.seq.to_le_bytes())?;
        writer.write_all(&self.offset.to_le_bytes())?;
        writer.write_all(&self.length.to_le_bytes())?;
        writer.write_all(&self.payload)?;
        let marker = if self.committed {
            MARKER_COMMITTED
        } else {
            MARKER_PENDING
        };
        writer.write_all(&[marker])?;
        Ok(())
    }

    /// Attempt to deserialize one entry from `reader`.
    ///
    /// # Return values
    /// - `Ok(Some(entry))` — a complete, well-formed entry was read.
    /// - `Ok(None)`        — the reader was at a clean EOF (zero bytes read
    ///                       before the header started).
    /// - `Err(WalError::CorruptEntry { sequence })` — the header was read
    ///   successfully but the payload or marker bytes were truncated.  The
    ///   caller decides whether this is fatal (non-terminal entry) or ignorable
    ///   (terminal truncation during a crash).
    /// - `Err(WalError::IoError(_))` — an unexpected I/O error.
    pub fn deserialize(reader: &mut impl Read) -> Result<Option<Self>, WalError> {
        // ── Read the 24-byte header ──────────────────────────────────────────
        let mut header = [0u8; HEADER_SIZE];

        // A clean EOF before the first header byte means the WAL is empty (or
        // we have read all entries).
        match reader.read(&mut header[..1]) {
            Ok(0) => return Ok(None),
            Ok(_) => {}
            Err(e) => return Err(WalError::IoError(e)),
        }

        // We have at least one header byte — now require the rest.
        read_exact_or_corrupt(reader, &mut header[1..], 0)?;

        let seq = u64::from_le_bytes(header[0..8].try_into().unwrap());
        let offset = u64::from_le_bytes(header[8..16].try_into().unwrap());
        let length = u64::from_le_bytes(header[16..24].try_into().unwrap());

        // Guard against unreasonably large payloads (e.g. from a corrupt
        // length field that spans into the next entry's bytes).  64 MiB is a
        // generous upper bound for any real Switch Server record.
        const MAX_PAYLOAD: u64 = 64 * 1024 * 1024;
        if length > MAX_PAYLOAD {
            return Err(WalError::CorruptEntry { sequence: seq });
        }

        // ── Read `length` payload bytes ──────────────────────────────────────
        let mut payload = vec![0u8; length as usize];
        read_exact_or_corrupt(reader, &mut payload, seq)?;

        // ── Read the 1-byte commit marker ────────────────────────────────────
        let mut marker_buf = [0u8; 1];
        read_exact_or_corrupt(reader, &mut marker_buf, seq)?;

        let committed = match marker_buf[0] {
            MARKER_PENDING => false,
            MARKER_COMMITTED => true,
            // Any other byte is treated as uncommitted (safe default for
            // recovery: the entry will be replayed).
            _ => false,
        };

        Ok(Some(WalEntry {
            seq,
            offset,
            length,
            payload,
            committed,
        }))
    }

    /// Return the byte offset of the commit-marker byte within `wal.log`,
    /// given `entry_file_offset` — the position at which this entry begins in
    /// the file.
    ///
    /// Used by `WalWriter::commit_entry` to seek directly to the marker byte.
    pub fn marker_file_offset(entry_file_offset: u64, payload_length: u64) -> u64 {
        entry_file_offset + HEADER_SIZE as u64 + payload_length
    }
}

// ── Internal helpers ──────────────────────────────────────────────────────────

/// Call `read_exact` on `reader`, converting `UnexpectedEof` into
/// `WalError::CorruptEntry { sequence }` so the caller can distinguish a
/// truncated entry from a real I/O error.
fn read_exact_or_corrupt(
    reader: &mut impl Read,
    buf: &mut [u8],
    sequence: u64,
) -> Result<(), WalError> {
    reader.read_exact(buf).map_err(|e| {
        if e.kind() == ErrorKind::UnexpectedEof {
            WalError::CorruptEntry { sequence }
        } else {
            WalError::IoError(e)
        }
    })
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::io::Cursor;

    // ── Proptest strategy ─────────────────────────────────────────────────────

    /// Generate a `WalEntry` with an internally consistent `length` field
    /// (always equal to `payload.len()`).
    ///
    /// `proptest_derive::Arbitrary` cannot enforce cross-field invariants, so
    /// we use a manual strategy composed from `proptest`'s combinators instead.
    pub fn arb_wal_entry() -> impl Strategy<Value = WalEntry> {
        (
            any::<u64>(),              // seq
            any::<u64>(),              // offset
            proptest::collection::vec(any::<u8>(), 0..=256), // payload
            any::<bool>(),             // committed
        )
            .prop_map(|(seq, offset, payload, committed)| {
                let length = payload.len() as u64;
                WalEntry {
                    seq,
                    offset,
                    length,
                    payload,
                    committed,
                }
            })
    }

    // ── Unit tests ────────────────────────────────────────────────────────────

    #[test]
    fn new_sets_length_from_payload() {
        let entry = WalEntry::new(1, 0, b"hello".to_vec());
        assert_eq!(entry.length, 5);
        assert!(!entry.committed);
    }

    #[test]
    fn serialize_pending_marker_is_zero() {
        let entry = WalEntry::new(1, 0, b"data".to_vec());
        let mut buf = Vec::new();
        entry.serialize(&mut buf).unwrap();
        assert_eq!(*buf.last().unwrap(), MARKER_PENDING);
    }

    #[test]
    fn serialize_committed_marker_is_ff() {
        let mut entry = WalEntry::new(1, 0, b"data".to_vec());
        entry.committed = true;
        let mut buf = Vec::new();
        entry.serialize(&mut buf).unwrap();
        assert_eq!(*buf.last().unwrap(), MARKER_COMMITTED);
    }

    #[test]
    fn serialize_total_size_is_25_plus_payload() {
        let payload = b"hello world".to_vec();
        let entry = WalEntry::new(1, 0, payload.clone());
        let mut buf = Vec::new();
        entry.serialize(&mut buf).unwrap();
        assert_eq!(buf.len(), 25 + payload.len());
    }

    #[test]
    fn deserialize_returns_none_on_empty_reader() {
        let mut cursor = Cursor::new(Vec::<u8>::new());
        let result = WalEntry::deserialize(&mut cursor).unwrap();
        assert!(result.is_none());
    }

    #[test]
    fn deserialize_truncated_header_returns_corrupt_entry() {
        // Write only 10 bytes (less than the 24-byte header).
        let truncated = vec![0u8; 10];
        let mut cursor = Cursor::new(truncated);
        let err = WalEntry::deserialize(&mut cursor).unwrap_err();
        assert!(matches!(err, WalError::CorruptEntry { sequence: 0 }));
    }

    #[test]
    fn deserialize_truncated_payload_returns_corrupt_entry() {
        // Write a valid header claiming length=100 but supply only 10 payload
        // bytes.
        let seq: u64 = 7;
        let offset: u64 = 0;
        let length: u64 = 100;
        let mut buf = Vec::new();
        buf.extend_from_slice(&seq.to_le_bytes());
        buf.extend_from_slice(&offset.to_le_bytes());
        buf.extend_from_slice(&length.to_le_bytes());
        buf.extend_from_slice(&[0u8; 10]); // only 10 of 100 payload bytes

        let mut cursor = Cursor::new(buf);
        let err = WalEntry::deserialize(&mut cursor).unwrap_err();
        assert!(matches!(err, WalError::CorruptEntry { sequence: 7 }));
    }

    #[test]
    fn marker_file_offset_calculation() {
        // Entry starts at file offset 0, payload is 10 bytes.
        // Marker is at: 0 + 24 (header) + 10 (payload) = 34.
        assert_eq!(WalEntry::marker_file_offset(0, 10), 34);
        // Entry starts at 100, payload is 50 bytes → 100 + 24 + 50 = 174.
        assert_eq!(WalEntry::marker_file_offset(100, 50), 174);
    }

    // ── Property test ─────────────────────────────────────────────────────────

    // Feature: wal-crash-recovery, Property 1: WAL entry serialization round-trip
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]
        #[test]
        fn prop_wal_entry_round_trip(entry in arb_wal_entry()) {
            let mut buf = Vec::new();
            entry.serialize(&mut buf).expect("serialize must not fail");

            let mut cursor = Cursor::new(buf);
            let decoded = WalEntry::deserialize(&mut cursor)
                .expect("deserialize must not fail")
                .expect("must produce Some(entry)");

            prop_assert_eq!(entry, decoded);
        }
    }
}
