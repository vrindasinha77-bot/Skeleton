# Implementation Plan: CQRS Redis Connector (Day 5 — Pillar 5)

## Overview

Wire the WAL-backed `StorageEngine` into real Axum handlers under a strict CQRS discipline. Four new modules are created (`cqrs_storage.rs`, `bus.rs`, `reader_index.rs`, `subscriber.rs`), three existing files are modified (`handlers.rs`, `main.rs`, `Cargo.toml`), and 8 correctness properties are covered by property-based tests using `proptest`. Every task builds incrementally so the project compiles and passes `cargo test` at each checkpoint.

## Tasks

- [ ] 1. Prepare `Cargo.toml` and expose `range_map` internals needed by CQRS wrappers
  - Add `serde = { version = "1", features = ["derive"] }` to `[dependencies]` in `Cargo.toml`
  - Change `range_map` field on `StorageEngine` in `src/storage.rs` from private to `pub(crate)` so `CommandStorage` can read offset+length after a successful append without a second public getter
  - Run `cargo check` to confirm the project still compiles with no errors before adding any new files
  - _Requirements: 1.1, 2.1, 7.2_

- [ ] 2. Create `src/bus.rs` — `RangeUpdateBus` trait, `BusEvent`, `BusError`, `InMemoryBus`
  - [ ] 2.1 Implement `BusEvent` enum with `RangeUpdate { seq: u64, offset: u64, length: u64 }` and `Checkpoint { last_seq: u64 }` variants; derive `Debug`, `Clone`, `PartialEq`
    - `BusEvent` must be `Clone` so `tokio::sync::broadcast` can deliver it to multiple receivers
    - _Requirements: 3.3_
  - [ ] 2.2 Implement `BusError` enum with `ChannelClosed` and `Io(std::io::Error)` variants; implement `Display` and `std::error::Error`
    - _Requirements: 6.1_
  - [ ] 2.3 Define `RangeUpdateBus` async trait (`publish`, `subscribe`) and `BusReceiver` async trait (`recv`) using `async_trait`
    - `async_trait` is already in `Cargo.toml`; no new dependency needed
    - Both methods return `Result<_, BusError>`; rustdoc the Redis swap path on the trait
    - _Requirements: 3.1, 3.6_
  - [ ] 2.4 Implement `InMemoryBus` backed by `tokio::sync::broadcast` with capacity 1024; implement `InMemoryReceiver` mapping `RecvError::Closed` → `BusError::ChannelClosed` and `RecvError::Lagged` → `BusError::Io`
    - Silence zero-subscriber sends silently per Requirement 3.5: `let _ = self.sender.send(event);`
    - _Requirements: 3.2, 3.4, 3.5_
  - [ ]* 2.5 Write unit tests for `InMemoryBus` (in `#[cfg(test)]` inside `bus.rs`)
    - `publish` with zero subscribers returns `Ok(())`
    - `publish` with one subscriber delivers the exact event
    - Subscriber that falls behind 1024 events receives `BusError::Io` on the next `recv`
    - `BusError` `Display` outputs are non-empty strings
    - _Requirements: 3.2, 3.4, 3.5, 6.1_
  - [ ]* 2.6 Write property test for Property 3 — at-least-once delivery to all active subscribers
    - **Property 3: At-Least-Once Delivery to All Active Subscribers**
    - **Validates: Requirements 3.4**
    - Strategy: `(1usize..=8, any::<BusEvent>())` — for N subscribers, every one must `recv()` the event exactly once after `publish()`
    - Tag: `// Feature: cqrs-redis-connector, Property 3`
    - Minimum 256 cases

- [ ] 3. Create `src/cqrs_storage.rs` — `CommandStorage` and `QueryStorage` view types
  - [ ] 3.1 Implement `CommandStorage(pub Arc<parking_lot::Mutex<StorageEngine>>)` newtype with `append(&self, app_id: &str, data: &str) -> Result<AppendResult, WalError>` and `read(&self, seq: u64) -> Option<String>`
    - `AppendResult` is a struct `{ seq: u64, offset: u64, length: u64, raw_record: String }`
    - `append` must acquire the lock, call `guard.append()`, extract `(offset, length)` from `guard.range_map.get(&seq)`, then drop the lock — no `.await` while holding the lock guard
    - _Requirements: 1.1, 1.2, 2.1, 2.3, 7.2_
  - [ ] 3.2 Implement `QueryStorage { master_path: std::path::PathBuf }` newtype with `read_at(&self, offset: u64, length: u64) -> std::io::Result<String>`
    - Opens `master.dat` fresh per call; Ghost never touches the write-side `Mutex<StorageEngine>` — zero lock contention by design
    - `QueryStorage` must have **no** `append` method (compile-time enforcement of CQRS)
    - _Requirements: 2.1, 2.2, 5.5_
  - [ ]* 3.3 Write unit tests for `CommandStorage` and `QueryStorage` (in `#[cfg(test)]` inside `cqrs_storage.rs`)
    - `CommandStorage::append()` returns a correct `AppendResult` with matching `seq`, `offset`, `length`, and `raw_record`
    - `QueryStorage::read_at()` returns the exact bytes written to `master.dat`
    - `QueryStorage` compilation: add a comment `// no append() method — CQRS invariant` to document the deliberate omission
    - _Requirements: 2.1, 2.2, 2.3_
  - [ ]* 3.4 Write property test for Property 1 — record format invariant
    - **Property 1: Record Format Invariant**
    - **Validates: Requirements 1.1**
    - Strategy: `(any::<String>(), any::<String>())` filtered to non-empty; for each `(app_id, data)` assert `read(seq)` matches `format!("[{}] | [{}] | [{}]\n", seq, app_id, data)` exactly
    - Tag: `// Feature: cqrs-redis-connector, Property 1`
    - Minimum 256 cases
  - [ ]* 3.5 Write property test for Property 2 — `RangeUpdate` event carries correct fields and is published only after commit
    - **Property 2: RangeUpdate Event Carries Correct Fields and Is Published Only After Commit**
    - **Validates: Requirements 3.3, 4.1, 4.4**
    - Strategy: `(any::<String>(), any::<String>())` filtered to non-empty; after `CommandStorage::append()` succeeds the returned `AppendResult.(offset, length)` must match `guard.range_map.get(&seq)`; no event must be built when `append()` returns `Err`
    - Tag: `// Feature: cqrs-redis-connector, Property 2`
    - Minimum 256 cases

- [ ] 4. Checkpoint — compile gate after new storage modules
  - Declare `mod cqrs_storage;` and `mod bus;` in `src/main.rs`
  - Run `cargo test` to confirm all existing 73 WAL tests still pass and the two new modules compile
  - Ensure all tests pass, ask the user if questions arise.

- [ ] 5. Create `src/reader_index.rs` — query-side `ReaderIndex`
  - [ ] 5.1 Implement `ReaderIndex(pub Arc<parking_lot::RwLock<RangeMap>>)` with `new()`, `insert(seq, offset, length)`, `get(seq) -> Option<RangeMapEntry>`, and `reload_from_snapshot(snapshot_path: &Path) -> std::io::Result<u64>`
    - Use `parking_lot::RwLock` (not `std::sync`); `get()` acquires a read lock, `insert()` and `reload_from_snapshot()` acquire a write lock
    - `reload_from_snapshot` calls `range_map::deserialize_snapshot`, maps `WalError::IoError(e)` → `e`, other variants → `InvalidData`
    - `derive Clone` on `ReaderIndex` so it can be passed into handlers and the subscriber task
    - _Requirements: 5.1, 5.2, 5.3, 7.1_
  - [ ]* 5.2 Write unit tests for `ReaderIndex` (in `#[cfg(test)]` inside `reader_index.rs`)
    - `get()` on empty index returns `None`
    - `insert()` then `get()` returns the same `RangeMapEntry`
    - `reload_from_snapshot()` on a valid snapshot replaces the index
    - `reload_from_snapshot()` on a missing file returns `Err`
    - _Requirements: 5.1, 5.2, 5.3_

- [ ] 6. Create `src/subscriber.rs` — `spawn_subscriber` background task
  - [ ] 6.1 Implement `spawn_subscriber(bus: Arc<dyn RangeUpdateBus>, index: ReaderIndex, snapshot_path: PathBuf) -> tokio::task::JoinHandle<()>`
    - Outer loop: calls `bus.subscribe()`; on `Err` logs the error and sleeps 100 ms before retrying
    - Inner loop `run_receive_loop`: matches `BusEvent::RangeUpdate` → `index.insert()`; `BusEvent::Checkpoint` → `index.reload_from_snapshot()` (log error on failure, retain existing index); `Err(BusError::ChannelClosed)` → break inner loop (outer loop reconnects); `Err(BusError::Io)` → log warning and continue (lagged receiver policy)
    - Never panic — all error branches use `log::error!` or `log::warn!` and continue
    - _Requirements: 5.1, 5.2, 5.3, 6.2, 6.4, 6.5_
  - [ ]* 6.2 Write unit tests for `spawn_subscriber` (in `#[cfg(test)]` inside `subscriber.rs`)
    - Subscriber task processes a `RangeUpdate` and inserts it into the index (use `tokio::time::timeout`)
    - Subscriber task processes a `Checkpoint` event and reloads the index from a valid snapshot file
    - Subscriber task logs and continues on a lagged receiver error (send 1025 events to a capacity-1024 bus before subscribing)
    - Subscriber task reconnects after channel closure (drop the original `InMemoryBus`, provide a new one)
    - _Requirements: 5.1, 5.2, 5.3, 6.2, 6.5_

- [ ] 7. Checkpoint — compile gate after subscriber and reader_index
  - Declare `mod reader_index;` and `mod subscriber;` in `src/main.rs`
  - Run `cargo test` to confirm all tests pass with the four new modules declared
  - Ensure all tests pass, ask the user if questions arise.

- [ ] 8. Update `src/handlers.rs` — Flight write handler and new Ghost read handler
  - [ ] 8.1 Add `BookingRequest { payload: String }` and `ReadParams { seq: u64 }` structs deriving `serde::Deserialize` at the top of `handlers.rs`
    - `serde = { features = ["derive"] }` added in Task 1 provides the derive macro
    - _Requirements: 1.3_
  - [ ] 8.2 Rewrite `flight_book_handler` to accept `Json(body): Json<BookingRequest>` and `State(state): State<AppState>`, write through `state.command.append("flight", &body.payload)`, extract `AppendResult`, publish `BusEvent::RangeUpdate { seq, offset, length }` on `state.bus`, and return `Json(json!({ "status": "success", "app": "flight", "record_id": seq, "raw_file_data": raw_record }))`
    - Publish event **after** the lock is fully released (no `.await` while holding `Mutex` guard)
    - On `append()` `Err`: return HTTP 500 `{ "app": "flight", "error": "..." }` and do NOT publish
    - On bus publish `Err`: log the error but still return HTTP 200 (write is durable per Requirement 4.3)
    - Remove the old `flight_handler` placeholder (or keep as deprecated — align with routing in Task 9)
    - _Requirements: 1.1, 1.2, 1.3, 1.4, 1.5, 4.1, 4.3, 4.4, 6.3_
  - [ ] 8.3 Add `ghost_read_handler(app_id: AppId, Query(params): Query<ReadParams>, State(state): State<AppState>)` that looks up `state.reader_index.get(params.seq)`, reads `master.dat` bytes via `state.query.read_at(offset, length)`, and returns `Json(json!({ "app": "ghost", "seq": params.seq, "record": record }))`
    - Absent seq → HTTP 404 `{ "app": "ghost", "error": "seq N not found" }`
    - File read failure → HTTP 500 `{ "app": "ghost", "error": "..." }`
    - Ghost policy (write_permission = false) is enforced by the existing `AppId` extractor; no additional runtime check needed in the handler body
    - _Requirements: 2.2, 5.4, 5.5, 5.6, 6.3_
  - [ ] 8.4 Add `flight_error` and `ghost_error` private helper functions returning `(StatusCode, Json<Value>)` envelopes; replace all inline error tuples in both handlers with these helpers
    - _Requirements: 6.3_
  - [ ]* 8.5 Write unit tests for the new handler logic (in `#[cfg(test)]` inside `handlers.rs`)
    - Ghost handler returns 403 when called with a Flight `AppId` (policy mismatch — test via direct handler call with mocked state)
    - Flight handler returns 403 when called with a Ghost `AppId`
    - Ghost handler returns 404 for unknown seq (empty `ReaderIndex`)
    - Flight handler returns 500 on storage failure; master.dat is unmodified
    - Flight handler returns HTTP 200 and the write record even when bus publish fails (use a mock `RangeUpdateBus` that returns `Err(BusError::ChannelClosed)`)
    - Ghost and Flight error responses contain the correct `"app"` field
    - _Requirements: 1.4, 1.5, 2.2, 5.4, 6.3_
  - [ ]* 8.6 Write property test for Property 4 — Ghost returns 404 for every absent sequence number
    - **Property 4: Ghost Read Returns 404 for Every Absent Sequence Number**
    - **Validates: Requirements 5.4**
    - Strategy: `any::<u64>()` with an empty `ReaderIndex`; response status must be 404 and body must contain `"app": "ghost"` and an `"error"` field
    - Tag: `// Feature: cqrs-redis-connector, Property 4`
    - Minimum 256 cases
  - [ ]* 8.7 Write property test for Property 6 — per-app error envelopes
    - **Property 6: Per-App Error Envelopes**
    - **Validates: Requirements 6.3**
    - Strategy: generate error-producing inputs (missing seq, auth failure, storage failure, malformed body); for each failure response assert `"app"` field equals `"ghost"` or `"flight"` and `"error"` field is a non-empty string
    - Tag: `// Feature: cqrs-redis-connector, Property 6`
    - Minimum 256 cases
  - [ ]* 8.8 Write property test for Property 7 — no panics on malformed input
    - **Property 7: No Panics on Malformed Input**
    - **Validates: Requirements 6.4**
    - Strategy: `any::<Vec<u8>>()` as request body bytes; server must return a 4xx or 5xx status and must not panic
    - Tag: `// Feature: cqrs-redis-connector, Property 7`
    - Minimum 256 cases

- [ ] 9. Update `src/main.rs` — wire `AppState`, spawn `Subscriber_Task`, register `/ghost/read` route
  - [ ] 9.1 Replace `AppState` struct with the CQRS-aware version containing `command: CommandStorage`, `reader_index: ReaderIndex`, `query: QueryStorage`, `bus: Arc<dyn RangeUpdateBus>`
    - `Arc<dyn RangeUpdateBus>` requires `RangeUpdateBus: Send + Sync` (already specified in the trait definition)
    - _Requirements: 2.3, 2.5, 3.1_
  - [ ] 9.2 Update `main()` startup sequence: `StorageEngine::new()` → `CommandStorage(Arc::new(Mutex::new(engine)))` → `QueryStorage { master_path }` → `ReaderIndex::new()` → `InMemoryBus::new()` wrapped in `Arc<dyn RangeUpdateBus>` → `spawn_subscriber(bus.clone(), reader_index.clone(), snapshot_path)` → build `AppState` → build router → `axum::serve`
    - `snapshot_path` is `dir.join("snapshot.bin")` matching the constant in `storage.rs`
    - Add `GET /ghost/read` route pointing to `handlers::ghost_read_handler`
    - _Requirements: 5.1, 2.3, 2.4, 2.5_
  - [ ] 9.3 Add `use` declarations for all new modules (`cqrs_storage`, `bus`, `reader_index`, `subscriber`) and remove the now-replaced `std::sync::Arc<parking_lot::Mutex<StorageEngine>>` field from `AppState`
    - _Requirements: 2.1, 2.3_

- [ ] 10. Checkpoint — full integration compile and test gate
  - Run `cargo test` — all existing 73 WAL tests plus all new unit tests must pass
  - Run `cargo clippy -- -D warnings` and fix any warnings before proceeding
  - Ensure all tests pass, ask the user if questions arise.

- [ ] 11. Fault injection tests and remaining property-based tests
  - [ ] 11.1 Add fault injection test: mock `RangeUpdateBus` returning `Err(BusError::ChannelClosed)` on `publish()` — verify `flight_book_handler` returns HTTP 200, `master.dat` contains the record, zero events reach any subscriber
    - _Requirements: 4.3, 6.4_
  - [ ] 11.2 Add fault injection test: `QueryStorage::read_at()` on a deleted or unreadable `master.dat` — verify handler returns HTTP 500 Ghost error envelope
    - _Requirements: 5.5, 6.3_
  - [ ] 11.3 Add fault injection test: fill `InMemoryBus` broadcast channel past capacity (1024 events) before the subscriber consumes — verify subscriber logs the lag error and continues processing subsequent events correctly
    - _Requirements: 6.2, 6.5_
  - [ ] 11.4 Add fault injection test: corrupt the snapshot file, then send a `Checkpoint` event — verify `Subscriber_Task` logs the error and retains the previous index (no data loss)
    - _Requirements: 5.3, 6.2_
  - [ ]* 11.5 Write property test for Property 5 — Ghost read round-trip
    - **Property 5: Ghost Read Round-Trip**
    - **Validates: Requirements 5.5**
    - Strategy: `(non_empty_string, non_empty_string)` for `(app_id, data)`; after Flight write commits and `Subscriber_Task` processes the `RangeUpdate` event (wait via channel `recv` with timeout), Ghost `read` for the returned `seq` must return the exact record string `[{seq}] | [{app_id}] | [{data}]\n`
    - Tag: `// Feature: cqrs-redis-connector, Property 5`
    - Minimum 256 cases
  - [ ]* 11.6 Write property test for Property 8 — concurrent appends are serialized
    - **Property 8: Concurrent Appends Are Serialized**
    - **Validates: Requirements 7.3**
    - Strategy: `(2usize..=16)` concurrent Flight write tasks each appending a unique payload; after all tasks join: `master.dat` must contain exactly N records with no byte-level interleaving, all sequence numbers must be unique, and each record must be readable by its sequence number
    - Tag: `// Feature: cqrs-redis-connector, Property 8`
    - Minimum 256 cases

- [ ] 12. End-to-end integration test
  - [ ] 12.1 Write a single integration test that exercises the full write→sync→read flow in a `tempdir`
    - Start a `StorageEngine`, `InMemoryBus`, `ReaderIndex`, and call `spawn_subscriber` with a real snapshot path
    - Call `flight_book_handler` with a real `BookingRequest` → assert HTTP 200 and `record_id` present
    - Wait for the `Subscriber_Task` to process the event (use `tokio::time::timeout` of 100 ms on a second subscriber receiver)
    - Call `ghost_read_handler` with the returned `seq` → assert HTTP 200 and `record` matches the `[ID] | [APP] | [DATA]\n` format
    - Call `ghost_read_handler` with a non-existent seq (e.g. `seq + 9999`) → assert HTTP 404
    - _Requirements: 1.1, 1.5, 5.4, 5.5_

- [ ] 13. Final checkpoint — full test suite
  - Run `cargo test` — all tests (WAL baseline + new unit + fault injection + property + integration) must pass
  - Run `cargo clippy -- -D warnings` with zero warnings
  - Ensure all tests pass, ask the user if questions arise.

## Notes

- Tasks marked with `*` are optional and can be skipped for a faster MVP
- Each task references specific requirements for traceability
- The four compile-gate checkpoints (Tasks 4, 7, 10, 13) mirror the WAL spec structure and catch integration issues early
- Property tests use `proptest 1.x` already in `[dev-dependencies]`; all run a minimum of 256 cases
- The `parking_lot` lock rule is an absolute invariant — `std::sync` locks must never appear in new code
- `StorageEngine::range_map` is widened to `pub(crate)` in Task 1; this is the only change to existing storage internals
- The `master.dat` format `[ID] | [APP] | [DATA]\n` is a critical invariant and must not be altered by any task

## Task Dependency Graph

```json
{
  "waves": [
    { "id": 0, "tasks": ["1"] },
    { "id": 1, "tasks": ["2.1", "2.2"] },
    { "id": 2, "tasks": ["2.3"] },
    { "id": 3, "tasks": ["2.4"] },
    { "id": 4, "tasks": ["2.5", "2.6", "3.1"] },
    { "id": 5, "tasks": ["3.2"] },
    { "id": 6, "tasks": ["3.3", "3.4", "3.5"] },
    { "id": 7, "tasks": ["4"] },
    { "id": 8, "tasks": ["5.1"] },
    { "id": 9, "tasks": ["5.2", "6.1"] },
    { "id": 10, "tasks": ["6.2"] },
    { "id": 11, "tasks": ["7"] },
    { "id": 12, "tasks": ["8.1"] },
    { "id": 13, "tasks": ["8.2", "8.3"] },
    { "id": 14, "tasks": ["8.4"] },
    { "id": 15, "tasks": ["8.5", "8.6", "8.7", "8.8", "9.1"] },
    { "id": 16, "tasks": ["9.2", "9.3"] },
    { "id": 17, "tasks": ["10"] },
    { "id": 18, "tasks": ["11.1", "11.2", "11.3", "11.4"] },
    { "id": 19, "tasks": ["11.5", "11.6"] },
    { "id": 20, "tasks": ["12.1"] },
    { "id": 21, "tasks": ["13"] }
  ]
}
```
