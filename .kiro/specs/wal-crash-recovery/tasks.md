# Implementation Plan: WAL and Crash Recovery

## Overview

Implement Write-Ahead Logging and crash recovery for the Switch Server's Connector storage engine (`storage.rs`). The work proceeds in layers: binary format and error types first, then the write path, then recovery, then checkpoint management, then wiring everything into `StorageEngine`. Fault-injection infrastructure is introduced early because the property tests for the write path depend on it.

## Tasks

- [ ] 1. Add dependencies and define `WalError`
  - Add `proptest = "1"` and `proptest-derive = "0.5"` to `Cargo.toml` under `[dev-dependencies]`
  - Create `src/wal_error.rs` and define the `WalError` enum with variants `IoError(std::io::Error)`, `CorruptEntry { sequence: u64 }`, `CheckpointFailed`, and `RecoveryFailed`
  - Implement `std::fmt::Display`, `std::fmt::Debug`, and `std::error::Error` for `WalError`
  - Implement `From<std::io::Error>` for `WalError` (wraps into `WalError::IoError`)
  - Declare the module in `lib.rs` or `main.rs`
  - _Requirements: 6.1, 6.2_

- [ ] 2. Define the `IoBackend` trait and production implementation
  - Create `src/io_backend.rs`
  - Define `trait IoBackend` with methods mirroring the `std::fs::File` calls used by the WAL: `write_all`, `read_exact`, `seek`, `fsync`, `set_len` (for truncation), and `file_len`
  - Implement `RealIoBackend` that delegates to `std::fs::File`
  - Export both from the module
  - _Requirements: 6.4_

- [ ] 3. Define `WalEntry` and binary serialization
  - Create `src/wal_entry.rs`
  - Define `WalEntry` struct with fields `seq: u64`, `offset: u64`, `length: u64`, `payload: Vec<u8>`, `committed: bool`
  - Annotate with `#[cfg_attr(test, derive(proptest_derive::Arbitrary))]` after enabling the derive feature
  - Implement `WalEntry::serialize(writer: &mut impl Write) -> Result<(), WalError>` using the fixed binary format: 8-byte LE seq, 8-byte LE offset, 8-byte LE length, payload bytes, 1-byte commit marker (`0x00` or `0xFF`)
  - Implement `WalEntry::deserialize(reader: &mut impl Read) -> Result<Option<WalEntry>, WalError>` returning `Ok(None)` at clean EOF
  - _Requirements: 1.1, 1.2, 1.4_

- [ ]* 4. Write property test for WAL entry round-trip (Property 1)
  - **Property 1: WAL entry serialization round-trip**
  - **Validates: Requirements 1.1, 1.4**
  - Use `proptest` to generate arbitrary `WalEntry` values, serialize to a `Vec<u8>`, deserialize, and assert equality
  - Tag test: `// Feature: wal-crash-recovery, Property 1: WAL entry serialization round-trip`

- [ ] 5. Implement `WalWriter`
  - Create `src/wal_writer.rs`
  - Define `WalWriter<B: IoBackend>` with fields `backend: B` and `next_seq: u64`
  - Implement `WalWriter::open(path: &Path) -> Result<Self, WalError>` opening with `append(true), write(true)`, reading existing entries to determine `next_seq`
  - Implement `append_entry(&mut self, offset: u64, payload: &[u8]) -> Result<(u64, u64), WalError>` writing the entry with marker `0x00`, calling `fsync`, and returning `(seq, wal_file_offset)`
  - Implement `commit_entry(&mut self, seq: u64, entry_file_offset: u64) -> Result<(), WalError>` seeking to the commit-marker byte at `entry_file_offset + 24 + length` and writing `0xFF`, then calling `fsync`
  - _Requirements: 1.2, 1.3, 2.1, 2.2, 2.3_

- [ ] 6. Implement `WalReader`
  - Create `src/wal_reader.rs`
  - Define `WalReader` wrapping a `BufReader<File>`
  - Implement `WalReader::open(path: &Path) -> Result<Self, WalError>`
  - Implement `next_entry(&mut self) -> Result<Option<WalEntry>, WalError>`: return `Ok(None)` at clean EOF; return `Err(WalError::CorruptEntry { sequence })` if a non-terminal entry is truncated; silently discard a truncated final entry with a `log::warn!`
  - _Requirements: 3.2, 3.6, 6.3, 6.4_

- [ ] 7. Define `RangeMap` and snapshot serialization
  - In `src/range_map.rs` (new file or existing), define `RangeMapEntry { offset: u64, length: u64 }` and `type RangeMap = BTreeMap<u64, RangeMapEntry>`
  - Add serialization helpers: `serialize_snapshot(map: &RangeMap, last_seq: u64, writer: &mut impl Write) -> Result<(), WalError>` and `deserialize_snapshot(reader: &mut impl Read) -> Result<(u64, RangeMap), WalError>` using the fixed binary snapshot format from the design (8-byte last_seq, 8-byte entry count, then 24-byte entries)
  - _Requirements: 4.1, 4.2, 4.3, 5.4_

- [ ] 8. Checkpoint - Ensure error types, IoBackend, WalEntry, WalWriter, WalReader, and RangeMap compile and all existing tests pass
  - Ensure all tests pass, ask the user if questions arise.

- [ ] 9. Implement `FaultIoBackend` test double
  - In `src/io_backend.rs` (or `tests/helpers/fault_backend.rs`), add `FaultIoBackend` implementing `IoBackend`
  - Support configurable failure points: `fail_on_fsync_wal`, `fail_on_write_master`, `fail_on_fsync_master`, `fail_on_checkpoint_fsync`
  - When a failure point is armed, return `Err(io::Error::new(io::ErrorKind::Other, "injected fault"))`
  - _Requirements: 2.3, 2.4, 5.3_

- [ ] 10. Implement `StorageEngine::append()` with WAL integration
  - Modify `StorageEngine::append(&mut self, payload: &[u8]) -> Result<u64, WalError>` in `storage.rs`
  - Step 1: determine target offset from current end of `master.dat`
  - Step 2: call `wal_writer.append_entry(offset, payload)` → `(seq, wal_offset)`
  - Step 3: write payload to `master.dat` at `offset`, call `fsync`; on failure return `Err` with WAL entry left at `0x00`
  - Step 4: call `wal_writer.commit_entry(seq, wal_offset)`
  - Step 5: insert `seq → RangeMapEntry { offset, length }` into the range map
  - Step 6: call `checkpoint_manager.record_commit()`; if it returns `true`, trigger `run_checkpoint`
  - Return `Ok(seq)`
  - _Requirements: 2.1, 2.2, 2.3, 2.4, 2.5_

  - [ ]* 10.1 Write property test: commit marker set after every successful append sequence (Property 2)
    - **Property 2: Commit marker is set after every successful append sequence**
    - **Validates: Requirements 1.2, 2.2**
    - Generate arbitrary payload sequences, call `append()` for each, then open `wal.log` with `WalReader` and assert every entry has `committed = true`
    - Tag test: `// Feature: wal-crash-recovery, Property 2: Commit marker is set after every successful append sequence`

  - [ ]* 10.2 Write property test: WAL durable before master.dat write (Property 3)
    - **Property 3: WAL is durable before master.dat is written**
    - **Validates: Requirements 2.1**
    - Use `FaultIoBackend` with `fail_on_write_master` armed; call `append()`; assert `master.dat` contains no bytes from the payload
    - Tag test: `// Feature: wal-crash-recovery, Property 3: WAL is durable before master.dat is written`

  - [ ]* 10.3 Write property test: fsync failure on wal.log returns Err without touching master.dat (Property 4)
    - **Property 4: fsync failure on wal.log returns Err without modifying master.dat**
    - **Validates: Requirements 2.3**
    - Arm `fail_on_fsync_wal`; assert `append()` returns `Err(WalError::IoError(_))` and `master.dat` is unchanged
    - Tag test: `// Feature: wal-crash-recovery, Property 4: fsync failure on wal.log returns Err without modifying master.dat`

  - [ ]* 10.4 Write property test: master.dat write failure leaves WAL entry uncommitted (Property 5)
    - **Property 5: master.dat write failure leaves WAL entry uncommitted**
    - **Validates: Requirements 2.4**
    - Arm `fail_on_write_master`; call `append()`; open `wal.log` and assert the entry for the failing call has marker `0x00`
    - Tag test: `// Feature: wal-crash-recovery, Property 5: master.dat write failure leaves WAL entry uncommitted`

  - [ ]* 10.5 Write property test: successful append updates range map correctly (Property 6)
    - **Property 6: Successful append updates the range map with the correct offset and length**
    - **Validates: Requirements 2.5**
    - For arbitrary payloads, assert `range_map[seq].offset` and `range_map[seq].length` match the payload position and size
    - Tag test: `// Feature: wal-crash-recovery, Property 6: Successful append updates the range map with the correct offset and length`

- [ ] 11. Implement `StorageEngine::new()` with WAL recovery
  - Modify `StorageEngine::new(dir: &Path) -> Result<Self, WalError>` in `storage.rs`
  - If a snapshot file exists: deserialize it into the range map and note `last_seq`; otherwise start with empty range map and `last_seq = 0`
  - Open `wal.log` via `WalReader`; iterate entries in sequence order
  - For each entry with `committed = false` (marker `0x00`): write payload to `master.dat` at recorded offset, `fsync`, call `commit_entry`
  - For each entry with `committed = true` (marker `0xFF`): insert into range map
  - If `wal.log` does not exist, create an empty one
  - Open `WalWriter` with `next_seq = last_committed_seq + 1`
  - _Requirements: 3.1, 3.2, 3.3, 3.4, 3.5, 3.7, 4.1, 4.2, 4.3, 5.4_

  - [ ]* 11.1 Write property test: recovery exactly reconstructs range map (Property 7)
    - **Property 7: Recovery exactly reconstructs the range map from committed WAL entries**
    - **Validates: Requirements 3.2, 3.3, 3.4, 3.7, 4.1, 4.2, 4.3**
    - Construct a `wal.log` with arbitrary mix of committed and uncommitted entries; run `StorageEngine::new()`; assert range map contains exactly one entry per sequence number with matching offset and length
    - Tag test: `// Feature: wal-crash-recovery, Property 7: Recovery exactly reconstructs the range map from committed WAL entries`

  - [ ]* 11.2 Write property test: truncated final WAL entry is discarded without error (Property 8)
    - **Property 8: Truncated final WAL entry is discarded without error**
    - **Validates: Requirements 3.6**
    - Write N complete entries then truncate at an arbitrary byte position within the last entry's data; assert recovery succeeds and range map has exactly N entries
    - Tag test: `// Feature: wal-crash-recovery, Property 8: Truncated final WAL entry is discarded without error`

  - [ ]* 11.3 Write property test: corrupt non-terminal entry returns CorruptEntry (Property 12)
    - **Property 12: Corrupt non-terminal WAL entry returns WalError::CorruptEntry with the correct sequence number**
    - **Validates: Requirements 6.3**
    - Write K complete entries, corrupt a non-last entry's payload-length field to exceed remaining file bytes; assert `StorageEngine::new()` returns `Err(WalError::CorruptEntry { sequence: N })` for the right N
    - Tag test: `// Feature: wal-crash-recovery, Property 12: Corrupt non-terminal WAL entry returns WalError::CorruptEntry with the correct sequence number`

  - [ ]* 11.4 Write property test: no panic on arbitrary malformed WAL bytes (Property 13)
    - **Property 13: Recovery never panics on arbitrary malformed WAL bytes**
    - **Validates: Requirements 6.4**
    - Use `proptest` to generate arbitrary `Vec<u8>` as `wal.log` content; assert `StorageEngine::new()` does not panic (returns `Ok` or `Err`)
    - Tag test: `// Feature: wal-crash-recovery, Property 13: Recovery never panics on arbitrary malformed WAL bytes`

- [ ] 12. Checkpoint - Ensure append and recovery paths compile and all unit tests pass
  - Ensure all tests pass, ask the user if questions arise.

- [ ] 13. Implement `CheckpointManager`
  - Create `src/checkpoint_manager.rs`
  - Define `CheckpointManager { threshold: usize, committed_since_checkpoint: usize }`
  - Implement `record_commit(&mut self) -> bool` incrementing the counter and returning `true` when threshold is reached
  - Implement `run_checkpoint(&mut self, range_map: &RangeMap, wal_writer: &mut WalWriter, snapshot_path: &Path) -> Result<(), WalError>`:
    - Serialize range map to a temp file (e.g. `snapshot.tmp`)
    - `fsync` the temp file; on failure return `Err(WalError::CheckpointFailed)` leaving `wal.log` untouched
    - Rename temp file to canonical snapshot path
    - Truncate `wal.log` to zero bytes and reset `WalWriter::next_seq`
    - Reset `committed_since_checkpoint` to 0
  - During checkpoint, `append()` must not be called concurrently (document this constraint in comments; full locking is out of scope)
  - _Requirements: 5.1, 5.2, 5.3_

  - [ ]* 13.1 Write property test: checkpoint fires at threshold and resets WAL (Property 9)
    - **Property 9: Checkpoint fires at threshold and resets WAL and sequence counter**
    - **Validates: Requirements 5.1**
    - Configure a small threshold (e.g. 3), call `append()` that many times; assert snapshot file exists with correct range map, `wal.log` is zero bytes, and `next_seq` is greater than the last committed seq before checkpoint
    - Tag test: `// Feature: wal-crash-recovery, Property 9: Checkpoint fires at threshold and resets WAL and sequence counter`

  - [ ]* 13.2 Write property test: checkpoint failure leaves wal.log unchanged (Property 10)
    - **Property 10: Checkpoint failure leaves wal.log unchanged**
    - **Validates: Requirements 5.3**
    - Arm `fail_on_checkpoint_fsync` in `FaultIoBackend`; trigger a checkpoint; assert `wal.log` is byte-for-byte identical to its pre-checkpoint state and the call returned `Err(WalError::CheckpointFailed)`
    - Tag test: `// Feature: wal-crash-recovery, Property 10: Checkpoint failure leaves wal.log unchanged`

  - [ ]* 13.3 Write property test: recovery with snapshot replays only newer WAL entries (Property 11)
    - **Property 11: Recovery with snapshot replays only WAL entries newer than the snapshot**
    - **Validates: Requirements 5.4**
    - Create a snapshot encoding `last_seq = S`; write WAL entries with seq ≤ S and seq > S; run `StorageEngine::new()`; assert range map equals snapshot entries union WAL entries with seq > S, and no seq ≤ S entry caused a redundant write to `master.dat`
    - Tag test: `// Feature: wal-crash-recovery, Property 11: Recovery with snapshot replays only WAL entries newer than the snapshot`

- [ ] 14. Write integration tests
  - In `tests/wal_integration.rs`, write the following example-based integration tests:
  - `test_crash_and_recovery`: write N records, `std::mem::drop` the engine without flushing, reconstruct `StorageEngine::new()`, assert all N records appear in the range map with correct offsets and lengths
  - `test_checkpoint_then_recover`: write records past the checkpoint threshold, assert snapshot file exists and `wal.log` is empty, write more records, drop and reconstruct the engine, assert full range map is correct
  - `test_corrupt_nonterminal_entry_returns_error`: write 3 records, truncate `wal.log` mid-entry at a non-last position, assert `StorageEngine::new()` returns `Err(WalError::CorruptEntry { .. })`
  - _Requirements: 3.1, 3.3, 3.5, 5.1, 5.4, 6.3_

- [ ] 15. Final checkpoint - Ensure all tests pass
  - Ensure all tests pass, ask the user if questions arise.

## Notes

- Tasks marked with `*` are optional and can be skipped for a faster MVP; core durability is fully implemented without them
- Each task references specific requirements for traceability
- `FaultIoBackend` (task 9) must exist before property tests 10.2–10.4 and 13.2 can be written; the dependency graph encodes this ordering
- `WalWriter` returns `(seq, wal_file_offset)` from `append_entry`; the caller must store both until `commit_entry` is called
- Snapshot serialization uses fixed-width 24-byte entries (seq + offset + length), requiring no external encoding crate
- Property tests use `proptest` and `proptest-derive`; each is tagged with its property number and the requirements clause it validates
- Checkpoints are single-threaded; concurrent access safety is deferred to a future locking task

## Task Dependency Graph

```json
{
  "waves": [
    { "id": 0, "tasks": ["1", "2"] },
    { "id": 1, "tasks": ["3", "7"] },
    { "id": 2, "tasks": ["4", "5", "6"] },
    { "id": 3, "tasks": ["8"] },
    { "id": 4, "tasks": ["9"] },
    { "id": 5, "tasks": ["10.1", "10.2", "10.3", "10.4", "10.5", "11.1", "11.2", "11.3", "11.4"] },
    { "id": 6, "tasks": ["12"] },
    { "id": 7, "tasks": ["13.1", "13.2", "13.3"] },
    { "id": 8, "tasks": ["14"] },
    { "id": 9, "tasks": ["15"] }
  ]
}
```
