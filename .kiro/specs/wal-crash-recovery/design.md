# Design Document

## Overview

This design adds Write-Ahead Logging (WAL) and crash recovery to the Switch Server's Connector storage engine (`storage.rs`). The goal is to make every append operation durable and every startup self-healing, without requiring external dependencies beyond the Rust standard library for the core I/O path.

The approach follows the standard WAL protocol:

1. Before touching `master.dat`, write a `WalEntry` with a zero commit marker to `wal.log` and call `fsync`.
2. Write the payload to `master.dat` and call `fsync`.
3. Overwrite the entry's commit marker byte with `0xFF` and call `fsync` on `wal.log`.
4. At startup, replay any entry whose commit marker is still `0x00`, then rebuild the in-memory range map from all committed entries.

This ensures that any crash — before, during, or after a data-file write — leaves enough information on disk to either complete or safely discard the operation.

**Research findings that shaped this design:**

- The standard Rust approach for fixed-width binary I/O is `u64::to_le_bytes()` / `u64::from_le_bytes()` with `write_all` / `read_exact`. No external serialization crate is needed for the WAL record format, which keeps the dependency surface minimal. ([Rust RFC 980 — read_exact](https://rust-lang.github.io/rfcs/0980-read-exact.html))
- For property-based testing, [proptest](https://github.com/proptest-rs/proptest) is the idiomatic Rust choice. It supports `#[derive(Arbitrary)]` via `proptest-derive`, integrated shrinking, and runs at least 256 cases by default (configurable). We will use it for the round-trip and invariant properties.
- The WAL file must be opened with `O_APPEND` to prevent offset collisions on concurrent writes. `std::fs::OpenOptions::append(true)` sets this flag on all platforms.

---

## Architecture

The WAL sits between the caller and `master.dat`. Every mutation flows through the WAL before reaching the data file.

```mermaid
flowchart TD
    Caller -->|append(payload)| SE[StorageEngine]
    SE -->|1. write WalEntry, fsync| WAL[wal.log]
    SE -->|2. write payload, fsync| DAT[master.dat]
    SE -->|3. set commit marker 0xFF, fsync| WAL
    SE -->|4. insert offset+len| RM[RangeMap in-memory]

    subgraph Startup
        INIT[StorageEngine::new] -->|read snapshot?| SNAP[snapshot file]
        INIT -->|replay WAL| WAL
        INIT -->|rebuild| RM
    end
```

### Crash-safety guarantees

| Crash point | State on disk | Recovery action |
|---|---|---|
| Before WAL write | Neither file touched | No-op |
| After WAL write, before `master.dat` write | Entry has marker `0x00` | Replay write to `master.dat` |
| After `master.dat` write, before marker update | Entry has marker `0x00` | Replay write (idempotent at same offset) |
| After marker update | Entry has marker `0xFF` | Rebuild range map only |

---

## Components and Interfaces

### `WalEntry` (new struct)

Represents one record in `wal.log`.

```rust
pub struct WalEntry {
    pub seq:     u64,     // monotonically increasing sequence number
    pub offset:  u64,     // byte offset in master.dat where payload was / will be written
    pub length:  u64,     // byte length of payload
    pub payload: Vec<u8>, // raw record bytes
    pub committed: bool,  // false → 0x00, true → 0xFF on disk
}
```

### `WalError` (new enum)

```rust
pub enum WalError {
    IoError(std::io::Error),
    CorruptEntry { sequence: u64 },
    CheckpointFailed,
    RecoveryFailed,
}
```

`WalError` implements `std::error::Error` and `From<std::io::Error>` (wrapping into `WalError::IoError`). Every fallible WAL and recovery function returns `Result<_, WalError>`.

### `WalWriter` (new struct)

Owns the write handle to `wal.log`. Responsible for:

- Appending new `WalEntry` records (marker `0x00`).
- Seeking back to overwrite the commit marker byte (`0xFF`) after `master.dat` is confirmed durable.
- Calling `fsync` at the right points.

```rust
pub struct WalWriter {
    file: std::fs::File, // opened with append(true), write(true)
    next_seq: u64,
}

impl WalWriter {
    pub fn open(path: &Path) -> Result<Self, WalError>;
    pub fn append_entry(&mut self, offset: u64, payload: &[u8]) -> Result<u64, WalError>;
    // Returns sequence number of the new entry.
    pub fn commit_entry(&mut self, seq: u64, entry_file_offset: u64) -> Result<(), WalError>;
    // Seeks to the commit-marker byte of the entry at `entry_file_offset` and writes 0xFF.
}
```

`WalWriter::append_entry` returns the **file offset** of the entry just written (needed by `commit_entry` to seek back to its marker byte). The caller (StorageEngine) stores this alongside the sequence number until the data write is confirmed.

### `WalReader` (new struct)

Used during recovery only. Iterates over `wal.log` sequentially.

```rust
pub struct WalReader {
    reader: std::io::BufReader<std::fs::File>,
}

impl WalReader {
    pub fn open(path: &Path) -> Result<Self, WalError>;
    /// Returns Ok(None) at clean EOF, Ok(Some(entry)) for each complete entry,
    /// Err(WalError::CorruptEntry{..}) for a non-terminal truncated entry.
    pub fn next_entry(&mut self) -> Result<Option<WalEntry>, WalError>;
}
```

### `StorageEngine` (modified)

Two methods change:

**`new(dir: &Path) -> Result<Self, WalError>`**
1. If a snapshot file exists, load it into the range map and note its `last_seq`.
2. Open `wal.log` via `WalReader` and replay entries with `seq > last_seq`.
3. For each entry with marker `0x00`: write payload to `master.dat` at the recorded offset, `fsync`, then call `commit_entry`.
4. For each entry with marker `0xFF`: insert `(seq, offset, length)` into the range map.
5. Open `WalWriter` for subsequent appends (using the highest committed `seq + 1` as `next_seq`).

**`append(&mut self, payload: &[u8]) -> Result<u64, WalError>`**
1. Determine target offset = current end of `master.dat`.
2. Call `wal_writer.append_entry(offset, payload)` → get `(seq, wal_offset)`.
3. Write payload to `master.dat`, `fsync`.
4. Call `wal_writer.commit_entry(seq, wal_offset)`.
5. Insert `(seq, offset, payload.len())` into range map.
6. Return `Ok(seq)`.

### `CheckpointManager` (new struct)

Handles WAL rotation when the committed entry count reaches the configured threshold.

```rust
pub struct CheckpointManager {
    threshold: usize, // default 10_000
    committed_since_checkpoint: usize,
}

impl CheckpointManager {
    pub fn record_commit(&mut self) -> bool; // returns true when threshold is reached
    pub fn run_checkpoint(
        &mut self,
        range_map: &RangeMap,
        wal_writer: &mut WalWriter,
        snapshot_path: &Path,
    ) -> Result<(), WalError>;
}
```

`run_checkpoint` atomically:
1. Serializes the range map to a temp snapshot file.
2. `fsync`s and renames the temp file to the canonical snapshot path.
3. Truncates `wal.log` to zero bytes and resets `WalWriter::next_seq`.

---

## Data Models

### WAL Entry binary format

Each entry is a fixed-size header followed by a variable-length payload:

```
 Offset  Size  Field
 ──────  ────  ──────────────────────────────────────────
      0     8  Sequence number (u64, little-endian)
      8     8  Byte offset in master.dat (u64, little-endian)
     16     8  Payload length in bytes (u64, little-endian)
     24     N  Payload bytes (N = payload length)
   24+N     1  Commit marker (0x00 = pending, 0xFF = committed)
```

Total on-disk size: `25 + N` bytes per entry.

The commit marker is the **last** byte so it can be written with a single-byte seek-and-write after the payload is durable. No other bytes in the entry need to be rewritten.

### Snapshot file format

The snapshot serializes the range map as a simple binary structure:

```
 Offset  Size  Field
 ──────  ────  ──────────────────────────────────────────
      0     8  Last committed sequence number (u64, LE)
      8     8  Number of entries N (u64, LE)
  16+i*24  8   Sequence number of entry i (u64, LE)
  24+i*24  8   Byte offset in master.dat (u64, LE)
  32+i*24  8   Byte length (u64, LE)
```

Fixed-width, no external encoding library required.

### `RangeMap`

The existing in-memory map. After this change it is keyed by sequence number:

```rust
pub struct RangeMapEntry {
    pub offset: u64,
    pub length: u64,
}

pub type RangeMap = std::collections::BTreeMap<u64, RangeMapEntry>; // key = seq
```

Using `BTreeMap` preserves insertion order by sequence number, which is required for deterministic checkpoint serialization and recovery replay.

---


## Correctness Properties

*A property is a characteristic or behavior that should hold true across all valid executions of a system — essentially, a formal statement about what the system should do. Properties serve as the bridge between human-readable specifications and machine-verifiable correctness guarantees.*

### Property 1: WAL entry serialization round-trip

*For any* valid `WalEntry` value (arbitrary `seq`, `offset`, `length`-matched payload bytes, and `committed` flag), serializing the entry to a byte buffer and then deserializing it SHALL produce a value equal to the original entry.

**Validates: Requirements 1.1, 1.4**

---

### Property 2: Commit marker is set after every successful append sequence

*For any* sequence of payloads appended via `StorageEngine::append()` where every call returns `Ok`, reading back `wal.log` and inspecting the commit-marker byte of each entry SHALL yield `0xFF` for every entry in that sequence.

**Validates: Requirements 1.2, 2.2**

---

### Property 3: WAL is durable before master.dat is written

*For any* payload passed to `append()`, if a fault is injected immediately after the WAL `fsync` succeeds but before the first byte is written to `master.dat`, then `master.dat` SHALL contain no bytes from that payload.

**Validates: Requirements 2.1**

---

### Property 4: `fsync` failure on `wal.log` returns `Err` without modifying `master.dat`

*For any* payload and any simulated `fsync` failure on `wal.log`, the `append()` call SHALL return `Err(WalError::IoError(_))` and `master.dat` SHALL be byte-for-byte identical to its state before the call.

**Validates: Requirements 2.3**

---

### Property 5: `master.dat` write failure leaves WAL entry uncommitted

*For any* payload and any simulated write failure on `master.dat`, the `append()` call SHALL return `Err` and the corresponding WAL entry (identified by its sequence number) SHALL retain commit marker `0x00` in `wal.log`.

**Validates: Requirements 2.4**

---

### Property 6: Successful append updates the range map with the correct offset and length

*For any* payload appended via `append()` that returns `Ok(seq)`, the range map SHALL contain an entry for `seq` with `offset` equal to the byte offset at which the payload was written in `master.dat` and `length` equal to `payload.len()`.

**Validates: Requirements 2.5**

---

### Property 7: Recovery exactly reconstructs the range map from committed WAL entries

*For any* `wal.log` containing an arbitrary mix of entries with commit marker `0xFF` and entries with commit marker `0x00`, after `StorageEngine::new()` completes:

1. The range map SHALL contain exactly one entry per WAL sequence number (uncommitted entries are replayed and become committed).
2. For every sequence number `s`, `range_map[s].offset` and `range_map[s].length` SHALL equal the values recorded in the WAL entry for `s`.

**Validates: Requirements 3.2, 3.3, 3.4, 3.7, 4.1, 4.2, 4.3**

---

### Property 8: Truncated final WAL entry is discarded without error

*For any* valid `wal.log` containing N complete entries followed by a partial entry truncated at an arbitrary byte position within its header, running recovery SHALL complete without returning an error, the range map SHALL contain exactly the entries from the N complete entries, and the partial entry SHALL be silently discarded.

**Validates: Requirements 3.6**

---

### Property 9: Checkpoint fires at threshold and resets WAL and sequence counter

*For any* sequence of `append()` calls that reaches the configured threshold, after `StorageEngine` triggers a checkpoint:

- The snapshot file SHALL exist and encode a range map consistent with all committed entries up to the checkpoint.
- `wal.log` SHALL be zero bytes in length.
- The next sequence number assigned by `WalWriter` SHALL be greater than the last sequence number committed before the checkpoint.

**Validates: Requirements 5.1**

---

### Property 10: Checkpoint failure leaves `wal.log` unchanged

*For any* checkpoint attempt where a fault is injected at any step (snapshot write, `fsync`, or truncation), `wal.log` SHALL be byte-for-byte identical to its state before the checkpoint attempt, and the call SHALL return `Err(WalError::CheckpointFailed)`.

**Validates: Requirements 5.3**

---

### Property 11: Recovery with snapshot replays only WAL entries newer than the snapshot

*For any* snapshot encoding `last_seq = S` and any `wal.log` containing entries with a mix of sequence numbers (some ≤ S, some > S), after `StorageEngine::new()` completes, the range map SHALL equal the union of:

- All entries loaded from the snapshot (seq ≤ S).
- All WAL entries with seq > S (regardless of whether their commit marker was `0x00` or `0xFF` on disk — both are replayed or included).

No WAL entry with seq ≤ S SHALL be re-applied to `master.dat`.

**Validates: Requirements 5.4**

---

### Property 12: Corrupt non-terminal WAL entry returns `WalError::CorruptEntry` with the correct sequence number

*For any* `wal.log` where a non-last entry has its payload-length field set to a value that exceeds the remaining bytes in the file, `StorageEngine::new()` SHALL return `Err(WalError::CorruptEntry { sequence: N })` where `N` is the sequence number of the offending entry.

**Validates: Requirements 6.3**

---

### Property 13: Recovery never panics on arbitrary malformed WAL bytes

*For any* byte sequence used as the content of `wal.log` (including random bytes, all zeros, all `0xFF`, and partially valid entries), `StorageEngine::new()` SHALL NOT panic. The call SHALL return either `Ok` (if the bytes happen to form valid, complete, committed entries) or `Err(WalError::_)`.

**Validates: Requirements 6.4**

---

## Error Handling

### Error type hierarchy

All errors from WAL and recovery operations are reported through `WalError`:

```rust
pub enum WalError {
    IoError(std::io::Error),
    CorruptEntry { sequence: u64 },
    CheckpointFailed,
    RecoveryFailed,
}
```

`WalError` implements `std::fmt::Display`, `std::fmt::Debug`, and `std::error::Error`. The `From<std::io::Error>` implementation wraps I/O errors into `WalError::IoError`, enabling the `?` operator throughout all WAL and recovery code paths.

### No silent failures

Every function in the WAL path returns `Result<_, WalError>`. The `StorageEngine::append()` and `StorageEngine::new()` signatures change from their current forms to return `Result<_, WalError>`. Callers that previously received infallible results must now handle the `Err` case.

### Panic prevention

The WAL parser uses `read_exact` to read fixed-width fields. If `read_exact` returns `ErrorKind::UnexpectedEof` while reading a non-terminal entry's header, the entry is classified as `CorruptEntry`. If the same condition occurs on the final entry, it is treated as a truncation and discarded with a warning. No array indexing or slice operations that could panic are used on untrusted WAL bytes.

### fsync failure handling

`fsync` failures are treated as fatal for the current operation:

- `fsync` on `wal.log` failing → return `WalError::IoError`, do not write to `master.dat`.
- `fsync` on `master.dat` failing → return `WalError::IoError`, WAL entry remains at `0x00` for recovery to replay.
- `fsync` on the snapshot file failing during checkpoint → abort checkpoint, leave `wal.log` intact, return `WalError::CheckpointFailed`.

### Recovery error escalation

If recovery encounters a corrupt non-terminal entry, `StorageEngine::new()` returns `Err(WalError::CorruptEntry { sequence })` and the engine does not start. Manual intervention is required. This is preferable to silently skipping a corrupt entry in the middle of the log, which could mask data loss.

---

## Testing Strategy

### Dual testing approach

Unit and integration tests cover specific examples and error conditions. Property-based tests cover universal invariants across all valid inputs.

### Property-based testing library

**[proptest](https://github.com/proptest-rs/proptest)** (`proptest = "1"`, `proptest-derive = "0.5"`) is used for all property tests. `#[derive(Arbitrary)]` on `WalEntry` and related types provides generators with integrated shrinking. Each property test is configured to run a minimum of 256 cases via `ProptestConfig::with_cases(256)`.

Each property test is tagged with a comment in this format:

```
// Feature: wal-crash-recovery, Property N: <property_text>
```

### Unit tests (example-based)

- `wal_error_variants`: construct each `WalError` variant and match it (compile-time and runtime check).
- `recovery_on_missing_wal_log`: start `StorageEngine` with no `wal.log`, verify empty range map and `wal.log` created.
- `recovery_sequence_order`: write three entries in order, recover, verify all three appear in range map in seq order.
- `fsync_error_propagation`: verify that `WalError::IoError` is correctly propagated from each I/O call site.

### Property tests

One property-based test per correctness property, each referencing the property by number:

| Test name | Property |
|---|---|
| `prop_wal_entry_round_trip` | Property 1 |
| `prop_commit_marker_set_after_append_sequence` | Property 2 |
| `prop_wal_durable_before_master_dat` | Property 3 |
| `prop_fsync_failure_no_master_dat_write` | Property 4 |
| `prop_master_dat_failure_leaves_marker_zero` | Property 5 |
| `prop_append_updates_range_map` | Property 6 |
| `prop_recovery_reconstructs_range_map` | Property 7 |
| `prop_truncated_final_entry_discarded` | Property 8 |
| `prop_checkpoint_fires_at_threshold` | Property 9 |
| `prop_checkpoint_failure_leaves_wal_unchanged` | Property 10 |
| `prop_snapshot_plus_wal_selective_replay` | Property 11 |
| `prop_corrupt_nonterminal_returns_corrupt_entry` | Property 12 |
| `prop_no_panic_on_arbitrary_wal_bytes` | Property 13 |

### Fault injection

Properties 3–5 and 10 require fault injection. The design wraps `fsync` and `write` calls behind a thin trait (`IoBackend`) that has a real implementation and a test implementation with configurable failure points. `StorageEngine` takes the `IoBackend` as a generic parameter defaulting to the real implementation, so production code is unaffected.

### Integration tests

A small set of integration tests (3–5 examples) cover end-to-end scenarios:

- Write N records, simulate process kill (drop without flush), restart, verify all records readable and range map intact.
- Write records past the checkpoint threshold, verify snapshot file created and wal.log truncated, then write more records, restart, verify full range map.
- Write a record, corrupt `wal.log` by truncating mid-entry (non-last), verify `CorruptEntry` error returned.
