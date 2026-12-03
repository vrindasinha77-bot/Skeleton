# Requirements Document

## Introduction

This feature adds Write-Ahead Logging (WAL) and crash recovery to the Switch Server's Connector (Pillar 5) storage engine. Currently, `StorageEngine` writes records directly to `master.dat` and maintains an in-memory range map. A crash at any point during a write can corrupt `master.dat` or permanently lose the range map. The WAL mechanism durably records the intent to write before touching `master.dat`, and the recovery function restores both the range map and data-file consistency on startup.

## Glossary

- **StorageEngine**: The Rust struct defined in `storage.rs` that owns the write path to `master.dat` and the in-memory range map.
- **WAL**: Write-Ahead Log — a append-only file (`wal.log`) that records each write operation before it is applied to `master.dat`.
- **WAL_Entry**: A single record in `wal.log` describing one pending or completed write operation. Fields: sequence number, byte offset in `master.dat`, payload length, payload bytes, and a commit marker.
- **master.dat**: The primary data file managed by `StorageEngine`.
- **Range_Map**: The in-memory data structure mapping logical record identifiers to their byte offsets and lengths in `master.dat`.
- **Commit_Marker**: A fixed sentinel byte appended to a WAL_Entry after the corresponding write to `master.dat` is confirmed durable, indicating that entry is complete.
- **Recovery**: The startup procedure that reads `wal.log`, detects incomplete entries, replays any missing writes to `master.dat`, and rebuilds the Range_Map.
- **Sequence_Number**: A monotonically increasing integer assigned to each WAL_Entry that uniquely identifies the write operation.

## Requirements

### Requirement 1: WAL Entry Serialization

**User Story:** As a storage engine developer, I want WAL entries to be serialized in a well-defined binary format, so that the recovery function can parse them reliably after a crash.

#### Acceptance Criteria

1. THE StorageEngine SHALL serialize each WAL_Entry as: an 8-byte little-endian Sequence_Number, an 8-byte little-endian byte offset, an 8-byte little-endian payload length, the raw payload bytes, and a 1-byte Commit_Marker field initialized to `0x00`.
2. WHEN a WAL_Entry is fully written to `wal.log` and the corresponding write to `master.dat` is confirmed, THE StorageEngine SHALL overwrite the Commit_Marker byte of that entry with `0xFF`.
3. THE StorageEngine SHALL open `wal.log` with `O_APPEND` semantics so that concurrent writes do not corrupt existing entries.
4. FOR ALL valid WAL_Entry values written then read back, the deserialized entry SHALL equal the original entry (round-trip property).

---

### Requirement 2: Pre-Write WAL Logging

**User Story:** As a storage engine developer, I want every append operation to log its intent to the WAL before touching `master.dat`, so that no write is lost or partially applied without a recoverable record.

#### Acceptance Criteria

1. WHEN `StorageEngine::append()` is called with a payload, THE StorageEngine SHALL write a WAL_Entry with Commit_Marker `0x00` to `wal.log` and call `fsync` on `wal.log` before writing the payload to `master.dat`.
2. WHEN the write to `master.dat` is complete and `fsync` on `master.dat` succeeds, THE StorageEngine SHALL update the Commit_Marker of the corresponding WAL_Entry to `0xFF`.
3. IF `fsync` on `wal.log` fails, THEN THE StorageEngine SHALL return an `Err` to the caller without writing to `master.dat`.
4. IF writing to `master.dat` fails after the WAL_Entry is written, THEN THE StorageEngine SHALL return an `Err` and leave the WAL_Entry with Commit_Marker `0x00` so that recovery can replay it.
5. WHEN `append()` succeeds, THE StorageEngine SHALL insert the new record's offset and length into the Range_Map before returning `Ok`.

---

### Requirement 3: Startup Recovery

**User Story:** As a Switch Server operator, I want the storage engine to automatically repair any incomplete writes and rebuild the range map when the server starts, so that no manual intervention is needed after a crash.

#### Acceptance Criteria

1. WHEN `StorageEngine::new()` is called, THE StorageEngine SHALL invoke the recovery function before accepting any new append operations.
2. WHEN the recovery function reads `wal.log`, THE StorageEngine SHALL parse every WAL_Entry in Sequence_Number order.
3. WHEN the recovery function encounters a WAL_Entry with Commit_Marker `0x00`, THE StorageEngine SHALL write the entry's payload to `master.dat` at the recorded byte offset, call `fsync` on `master.dat`, and then update the Commit_Marker to `0xFF`.
4. WHEN the recovery function encounters a WAL_Entry with Commit_Marker `0xFF`, THE StorageEngine SHALL add the entry's offset and length to the Range_Map without writing to `master.dat`.
5. IF `wal.log` does not exist at startup, THEN THE StorageEngine SHALL create an empty `wal.log` and proceed with an empty Range_Map.
6. IF a WAL_Entry at the end of `wal.log` is truncated (fewer bytes than the fixed header size), THEN THE StorageEngine SHALL discard that partial entry and log a warning, treating the WAL as consistent up to the last complete entry.
7. WHEN recovery completes without error, THE StorageEngine SHALL be ready to accept new `append()` calls with the Range_Map fully populated from all committed entries.

---

### Requirement 4: Range Map Rebuild Consistency

**User Story:** As a storage engine developer, I want the rebuilt range map to exactly reflect the committed contents of `master.dat`, so that reads after recovery return the correct data.

#### Acceptance Criteria

1. WHEN recovery completes, THE Range_Map SHALL contain exactly one entry for each WAL_Entry whose Commit_Marker is `0xFF`.
2. WHEN recovery replays an uncommitted WAL_Entry, THE StorageEngine SHALL insert the replayed entry's offset and length into the Range_Map after confirming the write succeeded.
3. FOR ALL Sequence_Numbers present in a fully committed WAL, the Range_Map entry for that Sequence_Number SHALL reference the same byte offset and length as the corresponding WAL_Entry (invariant property).

---

### Requirement 5: WAL Rotation and Size Bound

**User Story:** As a Switch Server operator, I want `wal.log` to remain bounded in size, so that recovery time and disk usage do not grow without limit.

#### Acceptance Criteria

1. WHEN the number of committed WAL_Entry records in `wal.log` reaches a configurable threshold (default: 10,000 entries), THE StorageEngine SHALL perform a checkpoint: write all current Range_Map state to a snapshot file, truncate `wal.log` to zero bytes, and reset the Sequence_Number counter to the value after the last committed entry.
2. WHEN a checkpoint is in progress, THE StorageEngine SHALL not accept new `append()` calls until the checkpoint write and `fsync` on the snapshot file complete.
3. IF a checkpoint operation fails at any step, THEN THE StorageEngine SHALL retain the existing `wal.log` unchanged and return an `Err` to the checkpoint caller.
4. WHEN `StorageEngine::new()` detects both a snapshot file and a `wal.log`, THE StorageEngine SHALL load the snapshot first, then replay only the WAL_Entry records with Sequence_Numbers greater than the snapshot's last committed Sequence_Number.

---

### Requirement 6: Error Propagation

**User Story:** As a storage engine developer, I want all I/O failures in the WAL and recovery paths to surface as typed errors, so that callers can handle or escalate them without silent data loss.

#### Acceptance Criteria

1. THE StorageEngine SHALL define a `WalError` enum with variants covering: `IoError(std::io::Error)`, `CorruptEntry { sequence: u64 }`, `CheckpointFailed`, and `RecoveryFailed`.
2. WHEN any WAL or recovery operation encounters an I/O error, THE StorageEngine SHALL wrap the error in `WalError::IoError` and return it via `Result`.
3. WHEN the recovery function encounters a WAL_Entry whose payload length field exceeds the remaining bytes in the file (excluding the last entry), THE StorageEngine SHALL return `WalError::CorruptEntry` with the offending Sequence_Number.
4. THE StorageEngine SHALL never panic on malformed WAL data; all error paths SHALL return `Err(WalError)`.
