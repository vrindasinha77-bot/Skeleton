# Implementation Plan: Black Box Recorder

## Overview

Implement Pillar 6 in the `switch_server` crate (`C:\Users\Admin\OneDrive\Documents\Skeleton\switch_server`) in Rust. Work proceeds in layers. First come the `blackbox` building blocks (sanitizer, sinks, request context, logger, file rotation, panic hook), which change no behavior. Then the `AppError` type and envelopes, the request middleware, and the conversion of the Guard and handlers. After that come the defect fixes (accurate bus events, recovery report, reader index seeding, subscriber loop, FlightBrain warning), `main.rs` startup wiring, and integration tests.

Every compile-gate checkpoint (tasks 2, 7, 15) must show `cargo build` with 0 warnings and `cargo test` with all tests passing (110 today, plus new ones). Each task below must also leave the crate compiling without warnings.

## Tasks

- [x] 1. Build the Black Box Recorder foundations (no behavior change)
  - [x] 1.1 Add the dependency and create the `blackbox` module skeleton
    - Add `futures-util` to `Cargo.toml` (default features off except what `FutureExt::catch_unwind` needs) and `proptest` to dev-dependencies if not already present
    - Create `src/blackbox/mod.rs` declaring `sanitize`, `sink`, `file_sink`, `context`, `logger`, `middleware`, `panic_hook`, `test_support`, each as a stub file with a one-line doc comment, and declare `mod blackbox;` in the crate root
    - Stub items that nothing uses yet must carry no dead-code warnings (create real items in later tasks rather than placeholder functions)
    - _Requirements: 1.8_

  - [x] 1.2 Implement `blackbox/sanitize.rs`
    - `escape_control(&str) -> String` escapes `\n`, `\r`, `\t`, every other control char below 0x20, and DEL (0x7F)
    - `client_value(&str) -> String` applies `escape_control`, then truncates to 256 chars and appends `...` when truncated
    - _Requirements: 8.3, 8.4_

  - [x] 1.3 Write property test for sanitizer (Property 1)
    - **Property 1: Sanitized client values contain no control characters and are bounded**
    - **Validates: Requirements 8.3, 8.4**
    - `proptest` with at least 256 cases over arbitrary strings; also example tests for empty, newline, tab, DEL, exactly 256, and 257 chars
    - Tag: `// Feature: black-box-recorder, Property 1: Sanitized client values contain no control characters and are bounded`

  - [x] 1.4 Implement `blackbox/sink.rs`
    - `LogSink` trait (`write_line`, `flush`), `StdoutSink` (println + flush), and `MemorySink` (`new() -> Arc<Self>`, `records() -> Vec<String>`, backed by `parking_lot::Mutex`)
    - _Requirements: 1.3, 10.1_

  - [x] 1.5 Implement `blackbox/context.rs`
    - `RouteApp`, `RequestCtx` (with `parking_lot::Mutex<Option<&'static str>>` for the verified app), `CtxSnapshot`, and `tokio::task_local! REQUEST_CTX`
    - `current()`, `set_verified_app()`, `is_valid_request_id()` (1 to 64 chars from `A-Za-z0-9-_`), `resolve_request_id()`, `generate_request_id()` (per-process prefix plus `AtomicU64` counter), `route_app_for()`
    - Add `tokio` features needed for `task_local` if not already enabled
    - _Requirements: 3.1, 3.2, 3.5_

  - [x] 1.6 Write property test for request IDs (Property 3)
    - **Property 3: Request ID validity and uniqueness**
    - **Validates: Requirements 3.2, 3.5**
    - Property over arbitrary strings against an independent reference predicate, plus a test that N generated IDs are all valid and pairwise distinct; example tests for empty, 65 chars, bad charset, and a valid reused header
    - Tag: `// Feature: black-box-recorder, Property 3: Request ID validity and uniqueness`

  - [x] 1.7 Implement `blackbox/logger.rs`
    - `format_utc(SystemTime) -> String` using the days-from-civil algorithm (no new time crate), output `YYYY-MM-DDTHH:MM:SS.mmmZ`
    - `format_record(ts, level, target, msg, ctx) -> String` producing `{ts} {LEVEL:<5} {target}{ req=<id>}{ app=<app>} {msg}` with `msg` passed through `escape_control`
    - `BlackBoxLogger` implementing `log::Log`: level filter, reads `context::current()`, fans out to all sinks
    - _Requirements: 1.2, 1.6, 3.4, 8.3_

  - [x] 1.8 Write property test for single-line records (Property 2)
    - **Property 2: Formatted log lines are single-line**
    - **Validates: Requirements 1.2, 2.4, 8.3**
    - Arbitrary level, target, message (including `\n`, `\r`, control chars), and optional context; assert no `\n` or `\r` in the output; example tests for `req=`/`app=` placement and omission outside a request
    - Tag: `// Feature: black-box-recorder, Property 2: Formatted log lines are single-line`

  - [x] 1.9 Write test for UTC timestamp formatting (Property 9)
    - **Property 9: UTC timestamp formatting matches known vectors and is monotonic**
    - **Validates: Requirements 1.2**
    - Assert the vectors for the epoch, `2024-02-29T12:00:00.000Z`, and `2026-11-28T18:45:15.123Z`; property that `a <= b` implies `format_utc(a) <= format_utc(b)`
    - Tag: `// Feature: black-box-recorder, Property 9: UTC timestamp formatting matches known vectors and is monotonic`

  - [x] 1.10 Implement `blackbox/file_sink.rs` with rotation
    - `FileSink::new(dir, max_bytes, max_files)`; `write_line` locks, opens (or reopens after failure), rotates when `size + line + 1 > max_bytes && size > 0`, and writes line plus newline in one `write_all`
    - Rotation shifts `blackbox.log.{n}` to `.{n+1}`, deletes beyond `max_files`, and renames the live file to `.1`
    - On any I/O failure: drop the handle, emit one stdout warning per failure streak via `println!` (not `log`), and keep serving; reset the warned flag on the next success; retry rotation on a later write
    - _Requirements: 1.3, 1.4, 2.1, 2.2, 2.3, 2.4_

  - [x] 1.11 Write property test for log rotation (Property 5)
    - **Property 5: Log file rotation preserves whole, bounded, ordered records**
    - **Validates: Requirements 2.1, 2.2, 2.4**
    - `proptest` over line-length vectors and small `max_bytes`/`max_files` using a temp dir; assert size bounds, file count bound, whole lines, and that retained lines (oldest file first) form a contiguous ordered suffix of what was written
    - Tag: `// Feature: black-box-recorder, Property 5: Log file rotation preserves whole, bounded, ordered records`

  - [x] 1.12 Write unit tests for `FileSink` failure fallback
    - First write without rotation; rotation on exceeding `max_bytes`; oldest file deleted beyond `max_files`
    - Failure then recovery: make the log path unwritable (for example a directory at `blackbox.log`), assert `write_line` does not panic and returns, then restore the path and assert the next write lands in the file
    - _Requirements: 1.4, 2.2, 2.3_

  - [x] 1.13 Implement `blackbox::init` and test support
    - `LoggerConfig`, `InitReport`, `level_from_env(var) -> (LevelFilter, bool)` (default `info`, flag set when `SWITCH_LOG` is set but invalid)
    - `init(config)` installs `BlackBoxLogger` with `StdoutSink` and `FileSink` via `log::set_boxed_logger` plus `set_max_level`; a second call is a no-op; logs one warning when the level was invalid
    - `blackbox::test_support::capture() -> Arc<MemorySink>`: installs a logger with a `MemorySink` once per process via `OnceLock` and returns the shared sink
    - Unit tests for `level_from_env` (unset, valid, invalid)
    - _Requirements: 1.1, 1.3, 1.5, 10.1_

  - [x] 1.14 Implement `blackbox/panic_hook.rs`
    - `install()` sets `std::panic::set_hook`; logs message, `file:line`, thread name, and request id (via `context::current()`) at `error`, then delegates to the previous hook
    - Panic payloads must never be placed in client responses
    - _Requirements: 7.1, 7.2_

- [x] 2. Checkpoint - Compile gate for foundations
  - `cargo build` shows 0 warnings and `cargo test` passes all tests (110 existing plus new). Ensure all tests pass, ask the user if questions arise.

- [x] 3. Implement the central error type
  - [x] 3.1 Create `src/error.rs` with `ErrorCode`, `AppError`, and `render_envelope`
    - Declare `mod error;` in the crate root
    - `ErrorCode` with `as_str`, `status`, `retryable` (true only for `StorageWriteFailed` and `VoiceProviderFailed`), `ghost_message`, `flight_message`, matching the design's code table
    - `AppError { code, status, detail }` with `new` and `with_status`
    - `render_envelope(code, status, app, request_id)` builds the Ghost, Flight, or unknown (Ghost shape, `"app":"unknown"`, plain message) JSON body with `Content-Type: application/json`; the message comes only from the code, never from `detail`
    - `ErrorMarker { code }` response extension
    - `IntoResponse for AppError` logs once (`error` for 5xx, `warn` for 4xx) with code, request id, and detail, reads `context::current()` for app and request id, and inserts `ErrorMarker`
    - _Requirements: 5.1, 5.2, 5.3, 5.4, 5.6, 6.1, 6.3, 6.4, 6.5_

  - [x] 3.2 Add `From` conversions into `AppError`
    - `From<WalError>` (`StorageWriteFailed`, 500), `From<VoiceError>` (`AudioEmpty`, `AudioUnsupported`, `NoSpeech`, `VoiceProviderFailed` with the existing statuses), `From<BusError>` (`InternalError`, 500)
    - Unit tests that each variant maps to the expected code and status
    - _Requirements: 6.2, 6.4_

  - [x] 3.3 Write property test for envelope rendering (Property 4)
    - **Property 4: Envelope rendering is a pure function of code and app**
    - **Validates: Requirements 5.1, 5.2, 5.3, 5.4, 5.6, 6.1, 6.5**
    - `proptest` over every `ErrorCode` and app in `{ghost, flight, unknown}` plus arbitrary request ids and `detail` strings: assert JSON content type, parseable body of the right shape, `request_id` echoed, fixed message independent of `detail`, and `retryable` true only for the two retryable codes
    - Tag: `// Feature: black-box-recorder, Property 4: Envelope rendering is a pure function of code and app`

- [x] 4. Implement request middleware and wire it into the router
  - [x] 4.1 Implement `blackbox/middleware.rs`
    - `blackbox_layer`: resolve request id and `RouteApp`, run `next.run(req)` inside `REQUEST_CTX.scope(...)` wrapped in `AssertUnwindSafe(...).catch_unwind()`
    - On panic return the 500 `INTERNAL_ERROR` envelope (no panic text); on a non-2xx response without `ErrorMarker`, rebuild the body as an envelope using the design's status-to-code table, discard the original body, and keep the `Allow` header on 405
    - Always set `X-Request-Id`; write one Access_Record per request (method, `client_value(path without query)`, status, latency ms, verified app or `unauthenticated`, rejection code if any) at `error`/`warn`/`info` by status
    - `with_blackbox(Router) -> Router`
    - _Requirements: 3.1, 3.3, 3.4, 4.1, 4.2, 4.3, 4.4, 4.5, 5.1, 5.4, 5.5, 7.1_

  - [x] 4.2 Factor `routes(state)` and wire `build_router`
    - In `main.rs`, move today's route table into `pub fn routes(state: AppState) -> Router` unchanged, and define `pub fn build_router(state) -> Router { blackbox::with_blackbox(routes(state)) }`
    - Keep existing tests compiling; update only assertions that read a plain-text framework-rejection body
    - _Requirements: 3.1, 5.5, 10.5_

- [x] 5. Convert the Guard to `AppError`
  - [x] 5.1 Convert `app_id.rs`
    - `FromRequestParts::Rejection = AppError`: `IdentityMissing` 401, `IdentityMalformed` 400, `IdentityInvalid` 401, `IdentityMismatch` 403, each with an internal detail that does not contain the submitted signature
    - Verify with `hex::decode` then `mac.verify_slice`; a non-hex or wrong-length signature yields `IdentityInvalid`
    - Replace the HMAC `.unwrap()` with an `InternalError` `AppError`; `generate_signature` returns `Option<String>`
    - Call `context::set_verified_app("ghost" | "flight")` on success
    - _Requirements: 4.2, 4.5, 6.2, 6.4, 7.3, 8.1_

  - [x] 5.2 Update `generate_signature` callers and Guard tests
    - Handle the `Option` in `main.rs` (banner generation) and in all tests; update Guard test assertions from plain-text bodies to envelope `code` and status
    - _Requirements: 6.4, 10.5_

- [x] 6. Convert handlers to `AppError`
  - [x] 6.1 Convert `handlers.rs` to `Result<Json<Value>, AppError>`
    - Every handler returns `AppError` on failure; policy write denial returns `WriteForbidden` 403; `StorageWriteFailed` via `?` on `WalError`
    - Replace `voice_error_response` with the `From<VoiceError>` conversion
    - `ghost_read_handler` returns `RecordNotFound` on a `ReaderIndex` miss and logs at `info` (sync lag versus bad id in the detail)
    - `ghost_voice_handler` logs `audio_bytes=` and `transcript_chars=` only; no audio, transcript, or query text in any log call
    - _Requirements: 6.2, 6.4, 8.1, 9.5_

  - [x] 6.2 Update existing endpoint tests for envelope bodies
    - Change assertions that compare plain-text bodies to parse the JSON envelope and check `error.code`; statuses stay the same
    - _Requirements: 6.4, 10.5_

- [x] 7. Checkpoint - Compile gate for error handling and handlers
  - `cargo build` shows 0 warnings and `cargo test` passes all tests. Ensure all tests pass, ask the user if questions arise.

- [x] 8. Fix accurate bus events and silent failures in booking
  - [x] 8.1 Add `AppendOutcome`, `append_record`, and `range_entries` to `storage.rs`
    - `pub struct AppendOutcome { seq, offset, length }`; `append_record(&mut self, app_id, data) -> Result<AppendOutcome, WalError>` holds today's three-phase WAL protocol, with `length` equal to the stored record length including the trailing newline
    - `append` becomes a thin wrapper returning `outcome.seq`, so the existing storage tests are unchanged
    - `range_entries(&self) -> Vec<(u64, RangeMapEntry)>` clones the Range_Map contents
    - _Requirements: 11.2, 11.3, 12.1_

  - [x] 8.2 Expose the outcome and entries through the CQRS wrappers
    - `CommandStorage::append` returns `Result<AppendOutcome, WalError>` using a single lock acquisition; `QueryStorage::range_entries` forwards to the engine; update existing callers and tests
    - _Requirements: 11.1, 11.2, 12.1_

  - [x] 8.3 Make the bus injectable
    - Change `AppState.bus` to `Arc<dyn RangeUpdateBus>`; add a test-only `FailingBus` whose `publish` returns `Err(BusError::PublishFailed(..))`
    - _Requirements: 10.6_

  - [x] 8.4 Fix `flight_book_handler`
    - Publish `BusEvent::RangeUpdate { seq, offset, length }` from the real `AppendOutcome` (no hardcoded `offset: 0`)
    - On publish `Err`, `log::warn!` with the seq and still return 200
    - On read-back failure, `log::warn!` with the seq and return 200 with `raw_file_data: null` (no `unwrap_or_default`)
    - _Requirements: 9.1, 9.2, 11.1, 11.2, 11.3_

  - [x] 8.5 Write property test for published bus events (Property 8)
    - **Property 8: Published bus events match the storage engine's own record of each booking**
    - **Validates: Requirements 11.1, 11.2, 11.3, 11.4**
    - Random sequences of `(passenger_name, seat, amount)` bookings against a temp-dir `StorageEngine`; assert each published event equals the engine's `(offset, length)` for its seq and that a `ReaderIndex` fed only by events equals the Range_Map
    - Tag: `// Feature: black-box-recorder, Property 8: Published bus events match the storage engine's own record of each booking`

  - [x] 8.6 Write tests for publish failure and read-back failure
    - With `FailingBus`: booking returns 200 and the captured log has a warning naming the seq
    - Read-back failure (for example remove or truncate `master.dat` after the append through a test seam): `raw_file_data` is `null`, a warning is logged, status is 200
    - _Requirements: 9.1, 9.2, 10.6, 10.7_

- [x] 9. Add the recovery report
  - [x] 9.1 Track the discarded truncated tail in `WalReader`
    - Add `truncated_tail_discarded: bool`, set when a terminal partial or corrupt entry is discarded, with an accessor
    - _Requirements: 9.4_

  - [x] 9.2 Add `RecoveryReport` and the startup summary
    - `recover(...)` returns `RecoveryReport { snapshot_loaded, snapshot_entries, committed_loaded, replayed, truncated_tail_discarded }`; `StorageEngine::new` logs one `info` line with those values and still returns `Self` or the existing `Result`
    - _Requirements: 9.4_

  - [x] 9.3 Write tests for the recovery summary
    - Build a temp dir with a snapshot, committed entries, an uncommitted entry, and a truncated tail; construct the engine and assert exactly one summary record with the expected counts and flags
    - _Requirements: 9.4, 10.7_

- [x] 10. Rebuild the ReaderIndex on startup
  - [x] 10.1 Add `ReaderIndex::seed` and `len`
    - `seed(&self, entries: &[(u64, IndexEntry)]) -> usize` inserts only absent keys (`entry().or_insert_with`) and returns the number inserted; never overwrites a bus-delivered entry
    - Unit test: seeding into an index that already holds bus-delivered entries
    - _Requirements: 12.1, 12.2_

  - [x] 10.2 Write property test for seeding (Property 7)
    - **Property 7: Seeding the ReaderIndex is idempotent and order-independent with respect to Bus events**
    - **Validates: Requirements 12.1, 12.2**
    - Generate storage range entries and an arbitrary ordered subset of events; assert seed-then-apply equals applying all entries as events, for any event order
    - Tag: `// Feature: black-box-recorder, Property 7: Seeding the ReaderIndex is idempotent and order-independent with respect to Bus events`

  - [x] 10.3 Add the startup seeding function and the restart test
    - In `main.rs`, add a `seed_reader_index(&QueryStorage, &ReaderIndex) -> usize` used by both `main` and tests; it seeds from `range_entries()` and logs one `info` record with the count
    - Restart test: write bookings, drop the engine, rebuild through the same startup path, and assert `GET /ghost/read/:id` for a pre-restart id returns 200
    - _Requirements: 12.1, 12.3, 12.4, 10.7_

- [x] 11. Fix the Ghost subscriber loop
  - [x] 11.1 Update `subscriber.rs`
    - Replace `while let Ok(..) = rx.recv().await` with a `match`: `Ok` applies the event and logs at `debug`; `Lagged(n)` logs a warning containing `n` and continues; `Closed` logs at `error` and breaks
    - Replace all `println!` with `log::info!`/`log::debug!`
    - _Requirements: 1.7, 9.3_

  - [x] 11.2 Write the lag and close test
    - Drive the loop with a broadcast channel of small capacity: overflow it to force `Lagged(n)`, assert the warning contains `n` and that later events are still applied, then drop the sender and assert an error log and task exit
    - _Requirements: 9.3, 10.7_

- [x] 12. Add the FlightBrain growth warning
  - [x] 12.1 Implement the warning in `flight_brain.rs`
    - `const GROWTH_WARN_STEP: usize = 10_000;` and `fn growth_warning_due(len) -> bool { len > STEP && len % STEP == 1 }`
    - `push_back` and `push_front` compute the new length under the write lock, release the lock at the end of its scope, then call `log::warn!` containing the length when due
    - _Requirements: 13.1, 13.2, 13.3, 13.4_

  - [x] 12.2 Write property test for the warning threshold (Property 6)
    - **Property 6: FlightBrain growth warning fires exactly at each threshold crossing**
    - **Validates: Requirements 13.1, 13.2**
    - Property over arbitrary `len` for `growth_warning_due`; boundary examples at 10_000, 10_001, 20_000, 20_001; count check that N pushes yield `max(0, (N - 1) / 10_000)` warnings
    - Tag: `// Feature: black-box-recorder, Property 6: FlightBrain growth warning fires exactly at each threshold crossing`

  - [x] 12.3 Write the log assertion and concurrency tests
    - Push 10,001 items into a `FlightBrain` with the capture sink installed and assert exactly one warning containing the length; 50 concurrent pushing threads complete without deadlock and with the expected warning count
    - _Requirements: 13.1, 13.3, 13.4, 10.7_

- [x] 13. Wire startup in `main.rs`
  - [x] 13.1 Implement the startup order and safe failure paths
    - Order: `blackbox::init` (before storage opens, `LoggerConfig` from `DATA_DIR` and `SWITCH_LOG`), `panic_hook::install`, `StorageEngine::new` (log failure at `error` then `exit(1)`), `seed_reader_index`, `spawn_subscriber`, listener bind, token banner, `axum::serve`
    - Listener bind error and `axum::serve` error: `log::error!` then `std::process::exit(1)`; no `.unwrap()` or `.expect()` on these paths
    - Print the identity-token banner with `println!` only (never `log`, never the Log_File); replace every other diagnostic `println!` in `main.rs` with `log` macros
    - _Requirements: 1.1, 1.7, 7.3, 7.4, 7.5, 8.2, 12.1_

- [x] 14. Write integration tests through the real router
  - [x] 14.1 Panic containment test
    - `with_blackbox(routes(state).route("/ghost/__panic", get(|| async { panic!("boom") })))`: assert a 500 `INTERNAL_ERROR` envelope with a request id, a body that does not contain `boom`, a logged panic record with the request id, and a 200 from the next request on the same router
    - _Requirements: 7.1, 10.3_

  - [x] 14.2 Sensitive-data and control-character test
    - Send a request with a valid signature, a booking body with a passenger name, a Ghost voice upload, a Ghost text query, and a path containing `%0A`; with a unique `X-Request-Id`, filter the capture sink and assert no record contains the signature, token, passenger name, audio bytes, transcript, or query text, and no raw control characters; also assert tokens appear in the banner output but not in log records
    - _Requirements: 8.1, 8.2, 8.3, 8.4, 10.4_

  - [x] 14.3 Error code table test
    - One case per row of the Requirement 6 table (missing, malformed, invalid signature, mismatch, write forbidden, storage failure via fault injection, invalid body 400 and 422, body too large, empty audio, unsupported audio, no speech, voice provider failed, verse not found, record not found, unknown route, wrong method with `Allow` kept, unsupported media type, internal error): assert status, `error.code`, envelope shape for the right app, `retryable` on Flight shapes, and the `X-Request-Id` header
    - _Requirements: 3.3, 5.1, 5.4, 5.5, 6.4, 6.5, 10.2_

- [x] 15. Final checkpoint - Build, tests, and unwrap audit
  - `cargo build` shows 0 warnings and `cargo test` passes all tests
  - Grep non-test code under `src/` for `.unwrap()` and `.expect(`; none may remain except the exempt fixed-width slice conversions in the WAL modules (`wal_entry.rs`, `wal_reader.rs`, `wal_writer.rs`, `range_map.rs`)
  - Ensure all tests pass, ask the user if questions arise.
  - _Requirements: 7.3, 10.5_

## Notes

- All property-test sub-tasks (Properties 1 to 9) are required, not optional, because Requirement 10 makes tests part of this feature's verification. No sub-task is marked with `*`.
- In task 1, `sink.rs` and `context.rs` come before `logger.rs` because `format_record` and `BlackBoxLogger` depend on `CtxSnapshot` and `LogSink`.
- Task 1.1 creates every stub module file up front so that later tasks do not edit `blackbox/mod.rs` concurrently.
- `log::set_logger` is process-global, so tests that inspect log output must use `blackbox::test_support::capture()` and filter records by a unique `X-Request-Id`.
- Property tests use `proptest` with at least 256 cases and are tagged with their property number.
- Tasks 8.6 and 14.x assume a test seam for forcing a read-back failure; add the smallest seam needed in `handlers.rs` or the storage wrapper, behind `#[cfg(test)]`.

## Task Dependency Graph

```json
{
  "waves": [
    { "id": 0, "tasks": ["1.1"] },
    { "id": 1, "tasks": ["1.2", "1.4", "1.5"] },
    { "id": 2, "tasks": ["1.3", "1.6", "1.7", "1.10", "1.14"] },
    { "id": 3, "tasks": ["1.8", "1.11", "1.13"] },
    { "id": 4, "tasks": ["1.9", "1.12"] },
    { "id": 5, "tasks": ["2"] },
    { "id": 6, "tasks": ["3.1"] },
    { "id": 7, "tasks": ["3.2"] },
    { "id": 8, "tasks": ["3.3"] },
    { "id": 9, "tasks": ["4.1"] },
    { "id": 10, "tasks": ["4.2"] },
    { "id": 11, "tasks": ["5.1"] },
    { "id": 12, "tasks": ["5.2"] },
    { "id": 13, "tasks": ["6.1"] },
    { "id": 14, "tasks": ["6.2"] },
    { "id": 15, "tasks": ["7"] },
    { "id": 16, "tasks": ["8.1", "8.3"] },
    { "id": 17, "tasks": ["8.2", "9.1", "10.1", "11.1", "12.1"] },
    { "id": 18, "tasks": ["8.4", "9.2", "10.2", "11.2", "12.2"] },
    { "id": 19, "tasks": ["8.5", "9.3", "10.3", "12.3"] },
    { "id": 20, "tasks": ["8.6", "13.1"] },
    { "id": 21, "tasks": ["14.1", "14.2", "14.3"] },
    { "id": 22, "tasks": ["15"] }
  ]
}
```
