# Requirements Document

## Introduction

This feature, Day 5 of Pillar 5 (The Connector), connects the WAL-backed StorageEngine to the Axum server and enforces a CQRS architecture across the two apps hosted by the Switch Server. The Flight app acts as the command side: its handlers write through `StorageEngine::append()`, which uses the three-phase WAL protocol. When a write commits, a RangeUpdate event is published to a Redis-style Pub/Sub bus so other components can sync their in-memory Range Map without re-reading `master.dat`. The Ghost app acts as the query side: it is completely read-only, holds a synced reader-side Range Map, and serves reads by sequence number. Redis is used only for cross-server coordination (Pub/Sub), never as the primary store; the primary store remains the custom hybrid engine (`master.dat` + WAL + Range Map).

The bus is initially implemented as an in-memory tokio broadcast channel behind an async trait, so no Redis server needs to be installed on the dev machine, with a documented swap path to the real `redis` crate later.

## Glossary

- **Switch_Server**: The unified Rust backend engine (Axum 0.7 + Tokio) powering multiple apps via `X-App-Id` header routing.
- **StorageEngine**: The WAL-protected append-only storage struct in `storage.rs`. Owns `master.dat`, `wal.log`, the write-side Range Map, and the CheckpointManager.
- **Command_Side**: The write path. Only the Flight app may issue commands.
- **Query_Side**: The read path. The Ghost app serves reads from a synced reader-side index.
- **CQRS_Segregation**: The architectural rule that Ghost handlers have no code path to `StorageEngine::append()`, enforced at the type level rather than only by a runtime policy flag.
- **AppId**: The verified app identity enum (`Ghost`, `Flight`) in `app_id.rs`, authenticated via HMAC-SHA256 on the `X-App-Id` header.
- **Guard**: The security layer (Pillar 2) comprising HMAC verification, the Policy Registry, and route binding. Blocks Ghost write attempts.
- **RangeUpdate**: An event payload published after a committed write, carrying the sequence number, byte offset, and length needed to insert a Range Map entry.
- **RangeUpdateBus**: An async Pub/Sub trait with `publish` and `subscribe` methods, implemented first by an in-memory tokio broadcast channel, later swappable for real Redis.
- **InMemoryBus**: The local development implementation of RangeUpdateBus using `tokio::sync::broadcast`.
- **Redis_Bus**: The future production implementation of RangeUpdateBus backed by the real Redis Pub/Sub. Out of scope for this feature; only the trait shape must accommodate it.
- **Reader_Index**: The query-side Range Map maintained by the Ghost app from consumed RangeUpdate events.
- **Range_Map**: The in-memory `BTreeMap<u64, RangeMapEntry>` mapping sequence numbers to byte offsets and lengths in `master.dat`.
- **master.dat**: The append-only primary data file. Record format is exactly `[ID] | [APP] | [DATA]\n` (critical invariant, unchanged by this feature).
- **AppState**: The shared Axum state struct holding the StorageEngine and bus handles.
- **Subscriber_Task**: The background tokio task that consumes RangeUpdate events from the bus and applies them to the Reader_Index.

## Requirements

### Requirement 1: Flight Write Path Through StorageEngine

**User Story:** As a Flight app developer, I want the flight write endpoint to persist real request data through the WAL-backed StorageEngine, so that every booking is durably recorded in `master.dat`.

#### Acceptance Criteria

1. WHEN a valid Flight request reaches the flight write endpoint, THE Flight_Handler SHALL call `StorageEngine::append()` with the application identifier and the request payload, and the appended record in `master.dat` SHALL use the exact format `[ID] | [APP] | [DATA]\n`.
2. WHEN `StorageEngine::append()` returns a sequence number, THE Flight_Handler SHALL call `StorageEngine::read()` with that sequence number and return the stored record in the HTTP response.
3. WHEN a valid Flight request reaches the flight write endpoint, THE Flight_Handler SHALL accept the booking payload from the request body instead of using a hardcoded value.
4. IF `StorageEngine::append()` returns an `Err`, THEN THE Flight_Handler SHALL return an HTTP 500 status with a Flight-app error envelope and SHALL NOT publish a RangeUpdate event.
5. WHEN `StorageEngine::append()` succeeds, THE Flight_Handler SHALL return an HTTP 200 status containing the record identifier and the raw stored record.

### Requirement 2: CQRS Command-Side Type Segregation

**User Story:** As a Switch Server developer, I want Ghost handlers to have no compile-time code path to `StorageEngine::append()`, so that CQRS write segregation is enforced by the type system and not only a runtime flag.

#### Acceptance Criteria

1. THE Switch_Server SHALL define a write-capable storage view type (Command_Storage) that exposes `append()` and `read()`, and a read-only storage view type (Query_Storage) that exposes `read()` but no `append()`.
2. THE Ghost_Handler SHALL accept only the Query_Storage type, so that any attempt to call `append()` from Ghost handler code fails to compile.
3. THE Flight_Handler SHALL use the Command_Storage type for writes and reads.
4. WHEN the Guard evaluates a Ghost identity, THE Guard SHALL enforce the existing AppPolicy with `write_permission` set to false, so a Ghost write attempt is rejected with HTTP 403 before reaching storage.
5. THE Switch_Server SHALL keep the Policy Registry check and the type-level segregation both active, so that either mechanism alone is sufficient to block a Ghost write.

### Requirement 3: Redis Pub/Sub Abstraction (RangeUpdateBus)

**User Story:** As a Switch Server developer, I want an async trait abstracting cross-server change notification, so that local development uses an in-memory bus and production can swap in real Redis without handler changes.

#### Acceptance Criteria

1. THE Switch_Server SHALL define the RangeUpdateBus async trait with a `publish` method taking a RangeUpdate event and a `subscribe` method returning a stream or receiver of RangeUpdate events, both returning `Result<T, BusError>`.
2. THE Switch_Server SHALL provide the InMemoryBus implementation backed by `tokio::sync::broadcast`, usable without a running Redis server.
3. THE RangeUpdate event payload SHALL carry the fields required for Range Map insertion: sequence number, byte offset, and record length.
4. WHEN the InMemoryBus publishes a RangeUpdate event, THE InMemoryBus SHALL deliver that event to every active subscriber at most once per publish call (at-least-once delivery; no subscriber receives an event zero times while subscribed).
5. IF no subscriber is connected when a RangeUpdate event is published, THEN THE InMemoryBus SHALL discard the event without returning an `Err` to the publisher.
6. THE RangeUpdateBus trait signature SHALL be implementable by the Redis_Bus (real `redis` crate) without changing publisher or subscriber call sites, as documented in the trait's rustdoc.

### Requirement 4: Publish on Committed Write

**User Story:** As a cross-server coordinator, I want a RangeUpdate event published for every committed write, so that query-side indexes can stay in sync with `master.dat`.

#### Acceptance Criteria

1. WHEN `StorageEngine::append()` commits a record (commit marker flipped to `0xFF`), THE Switch_Server SHALL publish a RangeUpdate event carrying the record's sequence number, byte offset, and length.
2. WHEN a checkpoint runs, THE Switch_Server SHALL publish a Checkpoint event on the RangeUpdateBus so subscribers can reload from the snapshot instead of applying post-truncation sequence numbers incorrectly.
3. IF publishing a RangeUpdate event fails, THEN THE Switch_Server SHALL log the error and return a success result for the write itself, because the write to `master.dat` is already durable.
4. THE Switch_Server SHALL publish the RangeUpdate event only after the append call fully succeeds, so that the event never advertises a record that is not committed.

### Requirement 5: Ghost Reader Index Sync

**User Story:** As a Ghost app reader, I want my reader-side Range Map updated automatically from RangeUpdate events, so that I can serve reads without accessing the write-side index or re-reading `master.dat`.

#### Acceptance Criteria

1. WHEN the Switch_Server starts, THE Switch_Server SHALL spawn a Subscriber_Task that subscribes to the RangeUpdateBus and applies each received RangeUpdate event to the Reader_Index.
2. WHEN a RangeUpdate event arrives, THE Subscriber_Task SHALL insert an entry mapping the event's sequence number to its offset and length in the Reader_Index.
3. WHEN a Checkpoint event arrives, THE Subscriber_Task SHALL reload the Reader_Index from the snapshot file and discard any pending events with sequence numbers at or below the snapshot's last sequence.
4. WHEN the Reader_Index does not contain the requested sequence number, THE Ghost read endpoint SHALL return HTTP 404 with a Ghost-app error envelope.
5. WHEN the Ghost read endpoint receives a valid sequence number present in the Reader_Index, THE Ghost_Handler SHALL read the record from `master.dat` at the mapped offset and length and return it in the HTTP response.
6. WHILE a Ghost read is in flight for a sequence number not yet synced, THE Ghost_Handler SHALL return HTTP 404 rather than blocking, and the record SHALL become readable on a subsequent request once the Reader_Index is synced.

### Requirement 6: Error Handling and Envelopes

**User Story:** As a Switch Server operator, I want all bus and read failures surfaced through typed errors and per-app error envelopes, so that failures are diagnosable without panics or silent data loss.

#### Acceptance Criteria

1. THE Switch_Server SHALL define a `BusError` enum covering I/O and channel-closed failures, returned via `Result` from all RangeUpdateBus operations.
2. WHEN the Subscriber_Task encounters a malformed or partial RangeUpdate event, THEN THE Subscriber_Task SHALL log the error and continue processing subsequent events.
3. THE Switch_Server SHALL return error responses shaped as per-app error envelopes (Ghost and Flight each with their own envelope structure) for every failure path in the new endpoints.
4. THE Switch_Server SHALL never panic on malformed request bodies, missing headers, or bus failures; all such paths SHALL return `Result`-based HTTP error responses.
5. WHEN the Subscriber_Task channel closes, THEN the Switch_Server SHALL log the closure and restart or recreate the subscription so the Reader_Index keeps syncing.

### Requirement 7: Concurrency and Locking

**User Story:** As a Switch Server developer, I want the new read and sync paths to use parking_lot locks and safe async patterns, so that the server complies with its locking rules under concurrent request load.

#### Acceptance Criteria

1. THE Switch_Server SHALL protect the Reader_Index with a `parking_lot::RwLock` (read-heavy workload), and the Switch_Server SHALL use only parking_lot locks, never `std::sync` locks.
2. THE Switch_Server SHALL not hold the StorageEngine mutex across an await point in any async handler.
3. WHEN multiple Flight writes execute concurrently, THE Switch_Server SHALL serialize storage appends through the existing mutex so that the three-phase WAL protocol is never interleaved.
4. WHILE a checkpoint is in progress, THE Switch_Server SHALL block new append calls until the checkpoint completes, preserving the existing CheckpointManager contract.
