# Requirements Document

## Introduction

This feature implements Pillar 6 (The Black Box Recorder) of the Switch Server: graceful error handling, centralized logging, and per-app error envelopes.

Today the server has no logger backend, so the existing `log::error!` and `log::warn!` calls produce no output. Failures are reported to clients as plain text `(StatusCode, &'static str)` tuples, several runtime paths still call `.unwrap()` (a port conflict at startup panicked the process), and some failures are swallowed (`let _ = bus.publish(...)`, `read(...).unwrap_or_default()`). The Black Box Recorder replaces this with one log pipeline, one error type, one response format per app, and containment of panics, so that any failure can be diagnosed after the fact from the log without exposing internals or secrets to clients.

The Black Box Recorder is built on the standard `log` crate facade with a custom Log_Sink. It does not use `tracing`.

Three existing defects found while specifying this feature are fixed as part of it: the Flight booking handler publishes a hardcoded offset of 0 on the bus (Requirement 11), the Ghost `ReaderIndex` starts empty after a restart so earlier records return 404 (Requirement 12), and the `FlightBrain` list grows without bound with no warning (Requirement 13). A fourth defect, the Ghost subscriber loop exiting on a lagged receiver so Ghost sync stops silently, is fixed under Requirement 9.

Existing HTTP status codes are kept. What changes is the response body shape (plain text becomes a JSON envelope), which clients must be told about.

## Glossary

- **Switch_Server**: The Axum 0.7 + Tokio backend hosting the Ghost and Flight apps, routed by the `X-App-Id` header.
- **Black_Box_Recorder**: The collection of components in this feature: logger, request middleware, error type, envelopes, and panic containment.
- **Log_Record**: One log line with a timestamp, level, target module, message, and optional `request_id` and `app` fields.
- **Log_Sink**: A destination for Log_Records. The production sinks are stdout and the Log_File. Tests use an in-memory sink.
- **Log_File**: The append-only file `blackbox.log` in the Data_Dir.
- **Data_Dir**: The directory that holds `master.dat`, `wal.log`, `snapshot.bin`, and the Log_File (`DATA_DIR` in `main.rs`).
- **Request_ID**: A short identifier unique to one HTTP request, attached to every Log_Record and error response for that request.
- **Access_Record**: The single Log_Record written when a request completes.
- **Guard**: The security layer (Pillar 2): HMAC verification of `X-App-Id`, route binding, and the Policy Registry.
- **AppError**: The single error type that every handler and extractor failure is converted into before a response is built.
- **Error_Envelope**: The JSON body returned for any non-2xx response.
- **Ghost_Envelope / Flight_Envelope**: The two app-specific variants of the Error_Envelope.
- **Sensitive_Data**: The HMAC secret, `X-App-Id` signatures and identity tokens, request bodies, audio bytes, transcripts, Ghost query text, and booking details such as passenger names.
- **Panic_Containment**: Converting a panic inside a request handler into a 500 response without stopping the server.
- **ReaderIndex**: The in-memory map from sequence number to offset and length that the Ghost app uses for reads.
- **Bus**: The message bus that carries `BusEvent` values (`RangeUpdate`, `Checkpoint`) from writers to the Ghost subscriber.
- **FlightBrain**: The in-memory linked list of committed Flight transactions.
- **Range_Map**: The StorageEngine's in-memory map from sequence number to the offset and length of a record in `master.dat`.

## Requirements

### Requirement 1: Centralized Logger

**User Story:** As a Switch Server operator, I want every module to write to one configured log pipeline, so that the existing and future log calls are visible and consistent.

#### Acceptance Criteria

1. WHEN the Switch_Server starts, THE Black_Box_Recorder SHALL install the logger before the StorageEngine opens, so that startup failures are recorded.
2. THE Black_Box_Recorder SHALL write each Log_Record with a UTC timestamp, level, target module, and message, plus `request_id` and `app` when emitted inside a request.
3. THE Black_Box_Recorder SHALL write each Log_Record to stdout and to the Log_File in the Data_Dir, opened in append mode.
4. IF the Log_File cannot be opened or written, THEN THE Black_Box_Recorder SHALL continue logging to stdout, record one warning naming the failure, and SHALL NOT stop serving requests.
5. THE Black_Box_Recorder SHALL read the minimum level from the `SWITCH_LOG` environment variable, and IF the variable is unset or invalid, THEN THE Black_Box_Recorder SHALL use `info` and record a warning when the value was invalid.
6. WHEN existing code calls `log::error!`, `log::warn!`, or other `log` macros (for example in `handlers.rs` and `wal_reader.rs`), THE Black_Box_Recorder SHALL emit those records without changes to the call sites.
7. THE Black_Box_Recorder SHALL replace the diagnostic `println!` calls in `subscriber.rs` and `main.rs` with Log_Records, except the token banner covered by Requirement 8.
8. THE Black_Box_Recorder SHALL be implemented on the standard `log` crate facade with a custom Log_Sink that writes to stdout and the Log_File, and SHALL NOT use the `tracing` crate.

### Requirement 2: Bounded Log File

**User Story:** As a Switch Server operator, I want the log file to stay a bounded size, so that logging cannot fill the disk.

#### Acceptance Criteria

1. WHEN the Log_File reaches a configured maximum size (default 10 MiB), THE Black_Box_Recorder SHALL rename it to `blackbox.log.1`, shift older files up by one, and start a new Log_File.
2. THE Black_Box_Recorder SHALL keep at most a configured number of rotated files (default 3) and delete the oldest beyond that.
3. IF rotation fails, THEN THE Black_Box_Recorder SHALL keep writing to stdout, record the failure, and retry on a later write.
4. THE Black_Box_Recorder SHALL NOT lose or split a Log_Record across a rotation: each record is written whole to exactly one file.

### Requirement 3: Request Correlation

**User Story:** As a Switch Server operator, I want every request tagged with an ID, so that I can follow one request through the log and match it to what the client saw.

#### Acceptance Criteria

1. WHEN a request arrives, THE Black_Box_Recorder SHALL assign a Request_ID before the Guard runs.
2. WHERE the request carries an `X-Request-Id` header, THE Black_Box_Recorder SHALL reuse it only if it is 1 to 64 characters from `A-Z a-z 0-9 - _`, and otherwise generate a new Request_ID.
3. THE Black_Box_Recorder SHALL return the Request_ID in the `X-Request-Id` response header on every response, including errors and rejections.
4. THE Black_Box_Recorder SHALL include the Request_ID in every Log_Record emitted while handling that request, and in the `request_id` field of every Error_Envelope.
5. THE Black_Box_Recorder SHALL generate Request_IDs that do not repeat within one process run.

### Requirement 4: Access Records

**User Story:** As a Switch Server operator, I want one summary line per request, so that I can see traffic, failures, and latency at a glance.

#### Acceptance Criteria

1. WHEN a request completes, THE Black_Box_Recorder SHALL write one Access_Record containing the Request_ID, HTTP method, path, status code, latency in milliseconds, and the app (`ghost`, `flight`, or `unauthenticated`).
2. THE Black_Box_Recorder SHALL derive the app in the Access_Record from the verified identity, never from an unverified header value.
3. THE Black_Box_Recorder SHALL omit the query string from the logged path.
4. THE Black_Box_Recorder SHALL log the Access_Record at `error` level for 5xx statuses, `warn` for 4xx, and `info` otherwise.
5. WHEN the Guard rejects a request, THE Black_Box_Recorder SHALL record the rejection reason (missing header, malformed header, invalid signature, identity mismatch, write forbidden) in the Access_Record without logging the submitted signature.

### Requirement 5: Per-App Error Envelopes

**User Story:** As an API client developer, I want every failure to arrive in a predictable JSON shape for my app, so that I can handle errors without parsing text.

#### Acceptance Criteria

1. THE Switch_Server SHALL return every non-2xx response from `/ghost*` and `/flight*` routes as an Error_Envelope with `Content-Type: application/json`.
2. THE Ghost_Envelope SHALL have the shape `{"app":"ghost","error":{"code":<string>,"message":<string>,"request_id":<string>}}`, where `message` is a short, eerie line in the Ghost Counselor persona (terse and unsettling, without abusive language).
3. THE Flight_Envelope SHALL have the shape `{"app":"flight","error":{"code":<string>,"message":<string>,"request_id":<string>,"retryable":<bool>}}`, where `message` is plain and `retryable` is true only when repeating the identical request is safe and may succeed.
4. WHEN the failing request has a verified identity, THE Switch_Server SHALL use that app's envelope. WHEN the identity is not verified, THE Switch_Server SHALL choose the envelope from the route prefix (`/ghost` or `/flight`), and for any other route SHALL use the Ghost_Envelope shape with `"app":"unknown"` and a plain (non-eerie) `message`.
5. THE Switch_Server SHALL include extractor and framework rejections (invalid JSON, body too large, unsupported media type, unknown route, wrong method) in the same envelope, not Axum's default plain text.
6. THE Switch_Server SHALL NOT include internal details in any envelope: no `WalError` text, file paths, OS error messages, stack traces, or panic messages.

### Requirement 6: Central Error Type

**User Story:** As a Switch Server developer, I want one error type with one mapping to responses and log levels, so that error handling is consistent and cannot be forgotten in a new handler.

#### Acceptance Criteria

1. THE Switch_Server SHALL define an `AppError` type that carries an HTTP status, a stable machine-readable `code`, and an internal detail string used only for logging, and THE Switch_Server SHALL derive the client-facing message from the `code` and the app, never from the internal detail.
2. THE Switch_Server SHALL provide conversions into `AppError` from `WalError`, `VoiceError`, `BusError`, and each Guard rejection, and handlers SHALL return `Result<_, AppError>` in place of `(StatusCode, &'static str)`.
3. WHEN an `AppError` is turned into a response, THE Black_Box_Recorder SHALL log it once at `error` for 5xx and `warn` for 4xx, including the code, Request_ID, and internal detail.
4. THE Switch_Server SHALL keep the existing HTTP status for each current failure and use these codes:

| Failure | Status | Code |
|---|---|---|
| Missing `X-App-Id` | 401 | `IDENTITY_MISSING` |
| Malformed `X-App-Id` or unknown app | 400 | `IDENTITY_MALFORMED` |
| Invalid signature | 401 | `IDENTITY_INVALID` |
| Identity does not match route | 403 | `IDENTITY_MISMATCH` |
| Write denied by policy | 403 | `WRITE_FORBIDDEN` |
| Storage append failed | 500 | `STORAGE_WRITE_FAILED` |
| Invalid or incomplete JSON body | 400 or 422 (as today) | `BODY_INVALID` |
| Body larger than the route limit | 413 | `BODY_TOO_LARGE` |
| Empty audio upload | 400 | `AUDIO_EMPTY` |
| Undecodable audio | 415 | `AUDIO_UNSUPPORTED` |
| No speech in transcript | 422 | `NO_SPEECH` |
| Voice provider failed | 502 | `VOICE_PROVIDER_FAILED` |
| No verse matches the query | 404 | `VERSE_NOT_FOUND` |
| Record absent or not yet synced | 404 | `RECORD_NOT_FOUND` |
| Unknown route | 404 | `ROUTE_NOT_FOUND` |
| Wrong HTTP method (framework rejection, `Allow` header kept) | 405 | `METHOD_NOT_ALLOWED` |
| Unsupported media type (framework rejection, such as a missing JSON content-type) | 415 | `MEDIA_TYPE_UNSUPPORTED` |
| Unexpected internal failure or panic | 500 | `INTERNAL_ERROR` |

5. THE Switch_Server SHALL set `retryable` to true for `STORAGE_WRITE_FAILED` and `VOICE_PROVIDER_FAILED`, and false for all other Flight failures, including `METHOD_NOT_ALLOWED` and `MEDIA_TYPE_UNSUPPORTED`.

### Requirement 7: Panic Containment and Safe Startup

**User Story:** As a Switch Server operator, I want a bug in one request to cost one 500 response and not the process, and I want startup problems reported as clear errors.

#### Acceptance Criteria

1. IF a request handler panics, THEN THE Black_Box_Recorder SHALL return a 500 `INTERNAL_ERROR` envelope with the Request_ID, log the panic message and location at `error` level with that Request_ID, and keep serving other requests.
2. THE Black_Box_Recorder SHALL install a panic hook that logs panics outside request handling (for example in the subscriber task), including the thread or task name.
3. THE Switch_Server SHALL NOT call `.unwrap()` or `.expect()` outside tests on any operation that can fail at runtime, including the listener bind and `axum::serve` calls in `main.rs` and the HMAC initialisation in `app_id.rs`. Infallible fixed-width slice conversions in the WAL modules are exempt.
4. IF the listener cannot bind (for example port 8080 is in use) or the server stops with an error, THEN THE Switch_Server SHALL log the failure at `error` level and exit with a non-zero status without a panic message.
5. IF the StorageEngine fails to start, THEN THE Switch_Server SHALL log the failure through the Log_Sink (not only stderr) before exiting with a non-zero status.

### Requirement 8: Sensitive Data Protection

**User Story:** As a Switch Server operator, I want logs that are safe to share and archive, so that a leaked log file does not leak identities or user content.

#### Acceptance Criteria

1. THE Black_Box_Recorder SHALL NOT write Sensitive_Data to any Log_Sink. Where size is useful it SHALL log lengths or counts instead (for example `audio_bytes=1024`, `transcript_chars=40`).
2. THE Switch_Server SHALL print the identity tokens in the startup banner to stdout only, and SHALL NOT write them to the Log_File.
3. THE Black_Box_Recorder SHALL escape control characters (including newlines) in every client-supplied value it logs, such as paths and `X-Request-Id`, so that a client cannot forge or split Log_Records.
4. THE Black_Box_Recorder SHALL truncate any single client-supplied value in a Log_Record to 256 characters.

### Requirement 9: No Silent Failures

**User Story:** As a Switch Server operator, I want failures that are currently ignored to show up in the log, so that data or sync problems are noticed.

#### Acceptance Criteria

1. IF publishing a `BusEvent` fails in `flight_book_handler`, THEN THE Switch_Server SHALL log a warning with the sequence number and still return success for the committed write.
2. IF the read-back of a just-written record fails in `flight_book_handler`, THEN THE Switch_Server SHALL log a warning with the sequence number and return success with `raw_file_data` set to `null`, because the write is already committed.
3. IF the Ghost subscriber receives a lagged notification reporting n missed events, THEN THE Switch_Server SHALL log a warning containing n and continue receiving events. IF the Bus channel is closed, THEN THE Switch_Server SHALL log at `error` level and stop the subscriber task.
4. WHEN storage recovery completes at startup, THE Switch_Server SHALL log one `info` summary with the number of committed entries loaded, the number of uncommitted entries replayed, whether a snapshot was loaded, and whether a truncated WAL tail was discarded.
5. WHEN a request is rejected because the Ghost `ReaderIndex` does not contain the requested sequence number, THE Switch_Server SHALL log at `info` level so that sync lag can be distinguished from client error.

### Requirement 10: Verifiability

**User Story:** As a Switch Server developer, I want logging and error behavior to be testable without reading files by hand, so that regressions in the Black Box Recorder are caught by `cargo test`.

#### Acceptance Criteria

1. THE Black_Box_Recorder SHALL write through a Log_Sink abstraction that tests can replace with an in-memory sink to capture Log_Records.
2. THE Switch_Server SHALL provide tests that drive the real router and assert, for each row of the Requirement 6 code table, the status, `code`, and envelope shape.
3. THE Switch_Server SHALL provide tests showing that a panicking handler returns a 500 envelope and that the next request on the same router succeeds.
4. THE Switch_Server SHALL provide tests that send requests containing a valid signature, a body, an audio payload, and a newline in the path, and assert that captured Log_Records contain none of the Sensitive_Data and no raw control characters.
5. THE Switch_Server SHALL keep all existing tests passing, updating assertions only where a response body changes from plain text to an Error_Envelope.
6. THE Switch_Server SHALL allow handler tests to inject a Bus whose `publish` fails, so that the warning required by Requirement 9.1 can be asserted.
7. THE Switch_Server SHALL provide tests covering Requirements 9.2, 9.3, 11, 12, and 13.

### Requirement 11: Accurate Bus Events

**User Story:** As a Ghost reader, I want bus events to carry the real location of each booking record, so that my reader index matches the storage engine.

#### Acceptance Criteria

1. WHEN `flight_book_handler` commits a booking, THE Switch_Server SHALL publish a `RangeUpdate` event whose `offset` and `length` equal the values stored for that sequence number in the Range_Map.
2. THE Switch_Server SHALL obtain the sequence number, offset, and length in the same StorageEngine lock acquisition as the append, so that the three values are consistent.
3. THE Switch_Server SHALL set the event `length` to the stored record length, including the trailing newline.
4. FOR ALL bookings, a ReaderIndex fed only by Bus events SHALL contain the same offset and length as the Range_Map (invariant).

### Requirement 12: Reader Index Rebuild on Startup

**User Story:** As a Ghost reader, I want records written before a restart to stay readable, so that a restart does not make existing records return 404.

#### Acceptance Criteria

1. WHEN the Switch_Server starts, after StorageEngine recovery (snapshot and WAL) completes and before the server accepts requests, THE Switch_Server SHALL seed the ReaderIndex with every entry in the recovered Range_Map.
2. WHEN a Bus event arrives for a sequence number already seeded, THE ReaderIndex SHALL end with the same entry as applying the event alone (idempotent).
3. WHEN seeding completes, THE Switch_Server SHALL log one `info` record with the number of entries seeded.
4. WHEN a record was written before a restart, THE Switch_Server SHALL return it from the Ghost read endpoint immediately after the restart.

### Requirement 13: FlightBrain Growth Warning

**User Story:** As a Switch Server operator, I want a warning when the FlightBrain list grows large, so that unbounded memory growth is noticed.

#### Acceptance Criteria

1. WHEN a push makes the FlightBrain length exceed 10,000, THE FlightBrain SHALL log a warning containing the current length.
2. THE FlightBrain SHALL emit the warning only when the length becomes 10,001 and each time it reaches a further multiple of 10,000 plus one (20,001, 30,001, and so on), and not on other pushes.
3. THE FlightBrain SHALL emit the warning itself, so that every caller is covered.
4. THE FlightBrain SHALL emit the warning after releasing the list lock.

## Out of Scope

- Distributed tracing, metrics endpoints, and log shipping to external services (including Redis).
- Per-app separate log files and log-level control per module at runtime.
- Log encryption or tamper-evidence.
- Rate limiting or alerting on repeated Guard rejections.
- Changing the WAL, StorageEngine, or bus behavior beyond adding log calls and the fixes in Requirements 9.3, 11, and 12.
- Re-syncing the Ghost ReaderIndex from storage after a subscriber lag. Known limitation: sequence numbers missed during a lag stay unreadable until restart, because startup seeding rebuilds the index.
