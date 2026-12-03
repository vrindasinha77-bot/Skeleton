# Design Document

## Overview

The Black Box Recorder (Pillar 6) gives the Switch Server one logging pipeline, one error type, and one JSON error shape per app. It is a new `blackbox` module plus a central `AppError` type, wired in at three points: logger installation at the top of `main`, a request-scoped middleware layer that assigns request IDs and renders error responses, and small edits to existing modules (`app_id.rs`, `handlers.rs`, `storage.rs`, `cqrs_storage.rs`, `reader_index.rs`, `subscriber.rs`, `bus.rs`, `flight_brain.rs`) so every failure path flows through `AppError` instead of returning `(StatusCode, &'static str)` or being silently dropped.

Three existing defects are fixed as part of this feature: the Flight booking handler publishing a hardcoded `offset: 0` (Req 11), the Ghost `ReaderIndex` starting empty after a restart (Req 12), and the unbounded `FlightBrain` list with no growth warning (Req 13). A fourth, the Ghost subscriber loop exiting silently on a lagged receiver, is fixed under Req 9.

The implementation uses only the standard `log` facade (no `tracing`), `parking_lot` locks, and adds one new dependency, `futures-util` (already present transitively via axum), for `catch_unwind` on an async future.

## Architecture

```mermaid
flowchart TD
    A[HTTP request] --> B[blackbox_layer: assign/validate Request-Id, resolve RouteApp]
    B --> C["REQUEST_CTX.scope(ctx, catch_unwind(next.run(req)))"]
    C --> D[Guard: AppId extractor]
    D -->|verified| E[set_verified_app]
    D -->|rejected| F[AppError -> IntoResponse]
    E --> G[Handler]
    G -->|Ok| H[Json response]
    G -->|Err AppError| F
    C -->|panic caught| I[500 INTERNAL_ERROR envelope]
    F --> J[render_envelope + ErrorMarker extension]
    H --> K[blackbox_layer: envelope fallback for marker-less non-2xx]
    J --> K
    I --> K
    K --> L[Write Access_Record, set X-Request-Id header]
    L --> M[Response to client]

    subgraph Logging
      N[log::Record] --> O[BlackBoxLogger]
      O --> P[StdoutSink]
      O --> Q[FileSink -> blackbox.log + rotation]
    end
    F -.logs once.-> N
    L -.writes Access_Record.-> N
```

Startup order in `main.rs`:

```mermaid
flowchart LR
    A[blackbox::init] --> B[panic_hook::install]
    B --> C[StorageEngine::new -> RecoveryReport logged]
    C --> D[seed ReaderIndex from range_entries, log count]
    D --> E[spawn_subscriber]
    E --> F[bind listener]
    F -->|Err| G[log error, exit 1]
    F -->|Ok| H[print token banner to stdout]
    H --> I[axum::serve]
    I -->|Err| G
```

Request IDs and the verified app name travel through a `tokio::task_local!` (`REQUEST_CTX`), not through function parameters, so existing `log::error!`/`log::warn!` call sites in `handlers.rs` and `wal_reader.rs` automatically gain `request_id`/`app` fields without being edited. This works because the handler future runs to completion inside the same task as the middleware's `REQUEST_CTX.scope(...)` future, and the panic hook (which runs synchronously during the poll that panics) reads the same task-local.

## Components and Interfaces

### `src/blackbox/mod.rs`

```rust
pub struct LoggerConfig {
    pub data_dir: PathBuf,
    pub level: log::LevelFilter,
    pub max_bytes: u64,   // default 10 * 1024 * 1024
    pub max_files: u32,   // default 3
}

pub struct InitReport {
    pub level: log::LevelFilter,
    pub level_source_invalid: bool, // true if SWITCH_LOG was set but unparsable
}

/// Installs the global logger (StdoutSink + FileSink) via
/// `log::set_boxed_logger` + `log::set_max_level`. Idempotent per process
/// (subsequent calls are no-ops; `log::set_boxed_logger` only succeeds once).
pub fn init(config: LoggerConfig) -> InitReport;

pub fn level_from_env(var: &str) -> (log::LevelFilter, bool); // (level, was_invalid)
```

### `src/blackbox/sink.rs`

```rust
pub trait LogSink: Send + Sync {
    fn write_line(&self, line: &str);
    fn flush(&self);
}

pub struct StdoutSink;
impl LogSink for StdoutSink { /* println! + stdout flush */ }

pub struct MemorySink { inner: parking_lot::Mutex<Vec<String>> }
impl MemorySink {
    pub fn new() -> Arc<Self>;
    pub fn records(&self) -> Vec<String>;
}
impl LogSink for MemorySink { /* push into inner */ }
```

### `src/blackbox/file_sink.rs`

```rust
struct FileSinkInner {
    file: Option<File>,
    size: u64,
    failed_warned: bool,
}

pub struct FileSink {
    dir: PathBuf,
    base_name: String,      // "blackbox.log"
    max_bytes: u64,
    max_files: u32,
    inner: parking_lot::Mutex<FileSinkInner>,
}

impl FileSink {
    pub fn new(dir: PathBuf, max_bytes: u64, max_files: u32) -> Self;
    fn ensure_open(&self, inner: &mut FileSinkInner) -> std::io::Result<()>;
    fn rotate(&self, inner: &mut FileSinkInner) -> std::io::Result<()>;
}
impl LogSink for FileSink {
    fn write_line(&self, line: &str) {
        // lock, ensure_open (reopen if previously failed), rotate if
        // size + line.len() + 1 > max_bytes and size > 0, write_all the
        // whole line + "\n" in one call, update size.
        // On any failure: drop file handle, set failed_warned, and if it
        // was not already warned, write ONE warning line directly to
        // stdout (println!, bypassing the logger to avoid recursion).
        // On next successful write, clear failed_warned.
    }
    fn flush(&self) { /* sync_all on the open file, ignore errors */ }
}
```

Rotation: delete `blackbox.log.{max_files}` if present, rename `blackbox.log.{n}` -> `blackbox.log.{n+1}` for `n` from `max_files-1` down to `1`, rename `blackbox.log` -> `blackbox.log.1`, then open a fresh `blackbox.log`. A single line larger than `max_bytes` is still written whole to its own (oversized) file rather than split.

### `src/blackbox/sanitize.rs`

```rust
/// Escapes \n, \r, \t and any other control char (and DEL, 0x7F) so the
/// result contains no byte < 0x20 except as the two-char escape, and no 0x7F.
pub fn escape_control(input: &str) -> String;

/// escape_control(input) then truncate to 256 chars, appending "..." if
/// truncated. Used for every client-supplied value placed in a Log_Record
/// or envelope (paths, X-Request-Id, etc).
pub fn client_value(input: &str) -> String;
```

### `src/blackbox/context.rs`

```rust
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RouteApp { Ghost, Flight, Unknown }

pub struct RequestCtx {
    pub id: String,
    pub route_app: RouteApp,
    verified_app: parking_lot::Mutex<Option<&'static str>>,
}

#[derive(Clone)]
pub struct CtxSnapshot { pub id: String, pub app: &'static str }

tokio::task_local! {
    pub static REQUEST_CTX: Arc<RequestCtx>;
}

pub fn current() -> Option<CtxSnapshot>;          // REQUEST_CTX.try_with(...)
pub fn set_verified_app(app: &'static str);        // called by AppId extractor
pub fn is_valid_request_id(s: &str) -> bool;        // 1..=64, [A-Za-z0-9-_]
pub fn resolve_request_id(header: Option<&str>) -> String; // reuse or generate
pub fn generate_request_id() -> String;             // "{start_nanos:x}-{counter:x}"
pub fn route_app_for(path: &str) -> RouteApp;       // "/ghost" | "/flight" | else
```

`generate_request_id` combines a per-process random/nanosecond-derived prefix fixed at process start with a `static AtomicU64` counter, so IDs never repeat within one run regardless of clock resolution.

### `src/blackbox/logger.rs`

```rust
pub struct BlackBoxLogger {
    sinks: Vec<Arc<dyn LogSink>>,
    level: log::LevelFilter,
}

impl log::Log for BlackBoxLogger {
    fn enabled(&self, metadata: &log::Metadata) -> bool { metadata.level() <= self.level }
    fn log(&self, record: &log::Record) {
        let ctx = context::current();
        let line = format_record(format_utc(SystemTime::now()), record.level(),
                                  record.target(), &record.args().to_string(),
                                  ctx.as_ref());
        for sink in &self.sinks { sink.write_line(&line); }
    }
    fn flush(&self) { for sink in &self.sinks { sink.flush(); } }
}

/// Pure function: builds one line, never containing '\n' or '\r'.
/// "{ts} {level:<5} {target} {req=<id> }{app=<app> }{msg}"
/// `msg` is passed through `sanitize::escape_control` first.
pub fn format_record(ts: &str, level: log::Level, target: &str, msg: &str,
                      ctx: Option<&context::CtxSnapshot>) -> String;

/// No new time crate: a small civil calendar calculation (Howard Hinnant's
/// days_from_civil algorithm) converts SystemTime -> (y,m,d,h,m,s,millis) ->
/// "YYYY-MM-DDTHH:MM:SS.mmmZ".
pub fn format_utc(t: SystemTime) -> String;
```

### `src/blackbox/middleware.rs`

```rust
pub async fn blackbox_layer(req: Request, next: Next) -> Response { /* ... */ }

/// Wraps a router's routes with the Black Box layer. Tests add extra
/// routes (e.g. a panicking one) to `router` before calling this.
pub fn with_blackbox(router: Router) -> Router {
    router.layer(axum::middleware::from_fn(blackbox_layer))
}
```

Behavior inside `blackbox_layer`:
1. Read `X-Request-Id`; `id = context::resolve_request_id(header)`; `route_app = context::route_app_for(req.uri().path())`.
2. Build `Arc<RequestCtx>`, run `REQUEST_CTX.scope(ctx.clone(), AssertUnwindSafe(next.run(req)).catch_unwind()).await`.
3. On `Err(panic payload)`: the panic hook already logged details; build the 500 `INTERNAL_ERROR` envelope via `error::render_envelope`.
4. On `Ok(response)`: if status is non-2xx and the response has no `ErrorMarker` extension (meaning Axum itself produced it — unknown route, method rejection, body-limit, unsupported media type, JSON rejection), rebuild the body as an envelope using this status -> code mapping and **discard** the original body text (never logged, may quote request content):

   | Status | Code |
   |---|---|
   | 400, 422 | `BODY_INVALID` |
   | 404 | `ROUTE_NOT_FOUND` |
   | 405 | `METHOD_NOT_ALLOWED` (keep `Allow` header) |
   | 413 | `BODY_TOO_LARGE` |
   | 415 | `MEDIA_TYPE_UNSUPPORTED` |
   | other 5xx | `INTERNAL_ERROR` |
   | other 4xx | `BODY_INVALID` |

5. Always set the `X-Request-Id` response header to `ctx.id`.
6. Write one Access_Record (method, `client_value(path_without_query)`, status, latency ms, `app` = verified app else `"unauthenticated"`, `code` from the `ErrorMarker` if present) at `error` (5xx) / `warn` (4xx) / `info` (else).

### `src/blackbox/panic_hook.rs`

```rust
/// Installs std::panic::set_hook. Logs at error: message, "file:line",
/// thread name, and request id (via context::current()) when present.
/// Delegates to the previous hook afterward (keeps default backtraces in
/// debug builds without printing panic text to clients).
pub fn install();
```

### `src/error.rs`

```rust
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ErrorCode {
    IdentityMissing, IdentityMalformed, IdentityInvalid, IdentityMismatch,
    WriteForbidden, StorageWriteFailed, BodyInvalid, BodyTooLarge,
    AudioEmpty, AudioUnsupported, NoSpeech, VoiceProviderFailed,
    VerseNotFound, RecordNotFound, RouteNotFound, MethodNotAllowed,
    MediaTypeUnsupported, InternalError,
}

impl ErrorCode {
    pub fn as_str(&self) -> &'static str;         // "IDENTITY_MISSING", ...
    pub fn status(&self) -> StatusCode;             // table below
    pub fn retryable(&self) -> bool;                // true only Storage/VoiceProvider
    pub fn ghost_message(&self) -> &'static str;    // persona table
    pub fn flight_message(&self) -> &'static str;   // plain table
}

pub struct AppError {
    pub code: ErrorCode,
    pub status: StatusCode,   // defaults to code.status(); BODY_INVALID may be 400 or 422
    pub detail: String,       // logged only, never sent to client
}

impl AppError {
    pub fn new(code: ErrorCode, detail: impl Into<String>) -> Self;
    pub fn with_status(code: ErrorCode, status: StatusCode, detail: impl Into<String>) -> Self;
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        // log once: error (5xx) / warn (4xx) with code, request id, detail
        // read CtxSnapshot for app + request_id
        // render_envelope(self.code, self.status, app, request_id)
        // insert ErrorMarker { code: self.code } as a response extension
    }
}

/// Shared by AppError::into_response and the middleware fallback.
pub fn render_envelope(code: ErrorCode, status: StatusCode, app: &str, request_id: &str) -> Response;

#[derive(Clone, Copy)]
pub struct ErrorMarker { pub code: ErrorCode }

impl From<crate::wal_error::WalError> for AppError { /* -> StorageWriteFailed, 500 */ }
impl From<crate::voice::VoiceError> for AppError { /* -> AudioEmpty/AudioUnsupported/NoSpeech/VoiceProviderFailed */ }
impl From<crate::bus::BusError> for AppError { /* -> InternalError, 500 (used only where a Result is required; handlers normally just warn-log on publish failure per Req 9.1) */ }
```

`app_id.rs`'s `FromRequestParts::Rejection` becomes `AppError`, constructed directly for each Guard failure (missing header -> `IdentityMissing`/401, malformed -> `IdentityMalformed`/400, bad signature -> `IdentityInvalid`/401, route mismatch -> `IdentityMismatch`/403); policy write-denial in handlers constructs `AppError::new(ErrorCode::WriteForbidden, ...)`.

### Changes to existing files

- **`app_id.rs`**: `Rejection = AppError`. HMAC init failure maps to `AppError::new(InternalError, "hmac key init failed")` instead of `.unwrap()`. Signature compared with `mac.verify_slice(&decoded)` after `hex::decode`; a non-hex or wrong-length signature yields `IdentityInvalid` without ever logging the submitted value. `generate_signature` returns `Option<String>` (`None` only if HMAC init fails); `main.rs` and tests handle the `Option`. On success, `context::set_verified_app("ghost" | "flight")`.
- **`handlers.rs`**: every handler signature becomes `-> Result<Json<Value>, AppError>`.
  - `flight_book_handler`: calls `cmd_storage.append(...) -> Result<AppendOutcome, WalError>` (maps to `AppError` via `?`), publishes `BusEvent::RangeUpdate { seq, offset, length }` using the real `AppendOutcome` fields (Req 11); a `Err` from `publish` is logged as a warning with the seq and the handler still returns 200; a failed read-back is logged as a warning with the seq and `raw_file_data` is `null` in the response (Req 9.2) instead of defaulting to an empty string.
  - `ghost_read_handler`: miss against `ReaderIndex` returns `AppError::new(RecordNotFound, ...)` and logs at `info` (Req 9.5) — distinguishing "not yet synced" from a bad id is a documentation-level distinction in the detail string, not a different code.
  - `ghost_voice_handler`: logs `audio_bytes=<len>` and `transcript_chars=<len>` only, never the audio or transcript content.
- **`storage.rs`**: new `pub struct AppendOutcome { pub seq: u64, pub offset: u64, pub length: u64 }`; new `append_record(&mut self, app_id: &str, data: &str) -> Result<AppendOutcome, WalError>` holding today's three-phase WAL protocol; existing `append` becomes `pub fn append(...) -> Result<u64, WalError> { self.append_record(app_id, data).map(|o| o.seq) }` so the 110 existing tests keep compiling unchanged. New `pub fn range_entries(&self) -> Vec<(u64, RangeMapEntry)>` clones the `RangeMap` contents for startup seeding. `recover(...)` returns `RecoveryReport { snapshot_loaded: bool, snapshot_entries: usize, committed_loaded: usize, replayed: usize, truncated_tail_discarded: bool }`; `StorageEngine::new` logs it once at `info` (Req 9.4) and still returns `Self`.
- **`wal_reader.rs`**: tracks `truncated_tail_discarded: bool`, set when a terminal partial/corrupt entry is discarded during a scan, with an accessor `WalReader::truncated_tail_discarded(&self) -> bool`, read by `recover` to populate `RecoveryReport`.
- **`cqrs_storage.rs`**: `CommandStorage::append(&self, app_id, data) -> Result<AppendOutcome, WalError>` (single lock acquisition, so seq/offset/length are consistent per Req 11.2); `QueryStorage::range_entries(&self) -> Vec<(u64, RangeMapEntry)>` forwards to the engine.
- **`reader_index.rs`**: `pub fn seed(&self, entries: &[(u64, IndexEntry)]) -> usize` inserts only keys absent from the map (`entry().or_insert_with(...)`, never overwriting anything a bus event already delivered) and returns the count actually inserted; `pub fn len(&self) -> usize`.
- **`subscriber.rs`**: loop becomes

  ```rust
  loop {
      match rx.recv().await {
          Ok(event) => { index.apply_event(&event); log::debug!(...); }
          Err(broadcast::error::RecvError::Lagged(n)) => log::warn!("ghost subscriber lagged by {n} events"),
          Err(broadcast::error::RecvError::Closed) => { log::error!("bus closed, stopping subscriber"); break; }
      }
  }
  ```

  replacing the current `while let Ok(event) = rx.recv().await` (which silently exits on `Lagged`), and all `println!` calls become `log::info!`/`log::debug!`.
- **`bus.rs`**: `AppState.bus: Arc<dyn RangeUpdateBus>` (was `Arc<InMemoryBus>`), so tests can inject a `FailingBus` that returns `Err(BusError::PublishFailed(..))` from `publish` to exercise Req 9.1.
- **`flight_brain.rs`**: `const GROWTH_WARN_STEP: usize = 10_000;` and a pure `fn growth_warning_due(len: usize) -> bool { len > GROWTH_WARN_STEP && len % GROWTH_WARN_STEP == 1 }`. `push_back`/`push_front` compute the new length while holding the write lock, drop the lock (end of the `inner.write()` scope), then call `log::warn!` if `growth_warning_due(new_len)` — satisfying "after releasing the list lock" without changing the public `FlightBrain` API.
- **`main.rs`**: order becomes `blackbox::init(...)` -> `panic_hook::install()` -> `StorageEngine::new` (logs `RecoveryReport`) -> seed `ReaderIndex` from `query_storage.range_entries()`, log the seeded count (Req 12) -> `spawn_subscriber` -> bind listener (`Err` -> `log::error!` + `std::process::exit(1)`, no `.unwrap()`) -> print token banner with `println!` only (bypassing `log`, Req 8.2) -> `axum::serve` (`Err` -> `log::error!` + `exit(1)`). `pub fn build_router(state: AppState) -> Router { blackbox::with_blackbox(routes(state)) }`, where `routes(state)` is today's route table factored out unchanged.

## Data Models

### Ghost_Envelope

```json
{"app":"ghost","error":{"code":"RECORD_NOT_FOUND","message":"Nothing lives at that number. Yet.","request_id":"1a2b3c-7"}}
```

### Flight_Envelope

```json
{"app":"flight","error":{"code":"STORAGE_WRITE_FAILED","message":"Storage write failed.","request_id":"1a2b3c-8","retryable":true}}
```

### Unknown envelope (unauthenticated / non-app route)

```json
{"app":"unknown","error":{"code":"ROUTE_NOT_FOUND","message":"No route matches this request.","request_id":"1a2b3c-9"}}
```

### Access_Record (one line, fields space-separated after the common prefix)

```
2026-11-28T18:45:15.123Z INFO  switch_server::blackbox::middleware req=1a2b3c-7 app=flight access method=POST path=/flight/book status=200 latency_ms=4
```

### Log_Record line format

```
2026-11-28T18:45:15.456Z WARN  switch_server::flight_brain req=1a2b3c-7 app=flight FlightBrain length=10001 exceeds growth threshold
```

General shape: `{utc_ts} {LEVEL:<5} {target}{ req=<id>}{ app=<app>} {escaped_message}`. The `req=`/`app=` segments are omitted when logged outside a request context (e.g. startup, subscriber task).

### ErrorCode table

| Code | Status | Retryable | Ghost message | Flight message |
|---|---|---|---|---|
| `IDENTITY_MISSING` | 401 | false | "Who knocks without a name?" | "Missing X-App-Id header." |
| `IDENTITY_MALFORMED` | 400 | false | "That name means nothing to me." | "Malformed or unknown X-App-Id." |
| `IDENTITY_INVALID` | 401 | false | "A false name fools no ghost." | "Invalid signature." |
| `IDENTITY_MISMATCH` | 403 | false | "You wear the wrong mask for this door." | "Identity does not match route." |
| `WRITE_FORBIDDEN` | 403 | false | "The dead do not write." | "Write access denied by policy." |
| `STORAGE_WRITE_FAILED` | 500 | true | "The record slipped into the dark." | "Storage write failed." |
| `BODY_INVALID` | 400 or 422 | false | "Your words made no sense to me." | "Request body is invalid." |
| `BODY_TOO_LARGE` | 413 | false | "You brought too much to this altar." | "Request body exceeds the size limit." |
| `AUDIO_EMPTY` | 400 | false | "You sent silence." | "Audio upload is empty." |
| `AUDIO_UNSUPPORTED` | 415 | false | "I cannot hear in that tongue." | "Unsupported audio format." |
| `NO_SPEECH` | 422 | false | "I heard only breath." | "No speech detected in audio." |
| `VOICE_PROVIDER_FAILED` | 502 | true | "The voice beyond went quiet." | "Voice provider failed." |
| `VERSE_NOT_FOUND` | 404 | false | "Even the Gita is silent on this." | "No matching verse found." |
| `RECORD_NOT_FOUND` | 404 | false | "Nothing lives at that number. Yet." | "Record not found or not yet synced." |
| `ROUTE_NOT_FOUND` | 404 | false | "No route matches this request." | "No route matches this request." |
| `METHOD_NOT_ALLOWED` | 405 | false | "Not that way." | "Method not allowed." |
| `MEDIA_TYPE_UNSUPPORTED` | 415 | false | "I do not understand that shape." | "Unsupported media type." |
| `INTERNAL_ERROR` | 500 | false | "Something broke in the dark." | "Internal error." |

(`ROUTE_NOT_FOUND`/`METHOD_NOT_ALLOWED`/`MEDIA_TYPE_UNSUPPORTED`/`BODY_INVALID`/`BODY_TOO_LARGE` are unauthenticated-route-shaped by default; when they occur on a verified request they still use that app's message/shape, per Req 5.4 — the table gives the "unknown"/Ghost-shape plain fallback text alongside the persona text used only for `app=ghost`.)

## Correctness Properties

*A property is a characteristic or behavior that should hold true across all valid executions of a system — essentially, a formal statement about what the system should do. Properties serve as the bridge between human-readable specifications and machine-verifiable correctness guarantees.*

### Property 1: Sanitized client values contain no control characters and are bounded

For any string, `sanitize::client_value` produces a string containing no byte less than `0x20` and no `0x7F`, is at most 256 characters plus the truncation marker, and returns any printable input of 256 characters or fewer unchanged (beyond nothing to escape).

**Validates: Requirements 8.3, 8.4**

### Property 2: Formatted log lines are single-line

For any level, target, context, and message string (including strings containing `\n`, `\r`, or arbitrary control characters), `logger::format_record` produces a string containing no `'\n'` and no `'\r'`.

**Validates: Requirements 1.2, 2.4, 8.3**

### Property 3: Request ID validity and uniqueness

For any string, `context::is_valid_request_id` accepts it if and only if its length is between 1 and 64 inclusive and every character is in `[A-Za-z0-9-_]`. For any sequence of N calls to `context::generate_request_id`, every generated ID passes `is_valid_request_id` and all N IDs are pairwise distinct.

**Validates: Requirements 3.2, 3.5**

### Property 4: Envelope rendering is a pure function of code and app

For every `ErrorCode` and every app in `{"ghost", "flight", "unknown"}`, `error::render_envelope` produces a response with `Content-Type: application/json` whose body parses as JSON matching that app's envelope shape, with `error.request_id` equal to the request id passed in, `error.message` equal to that code's fixed ghost/flight message (never any caller-supplied detail string), and — for the flight shape — `error.retryable` equal to `true` only when the code is `STORAGE_WRITE_FAILED` or `VOICE_PROVIDER_FAILED`.

**Validates: Requirements 5.1, 5.2, 5.3, 5.4, 5.6, 6.1, 6.5**

### Property 5: Log file rotation preserves whole, bounded, ordered records

For any sequence of line lengths and a configured `max_bytes`/`max_files`, after writing all lines through a `FileSink`: no retained file exceeds `max_bytes` unless it holds exactly one line that alone exceeds `max_bytes`; at most `max_files` rotated files (`.1`..`.max_files`) exist on disk in addition to the live file; every retained line appears whole (no record is split across two files); and the sequence of retained lines, read oldest-file-first, is a contiguous suffix of the full sequence of written lines, in original order.

**Validates: Requirements 2.1, 2.2, 2.4**

### Property 6: FlightBrain growth warning fires exactly at each threshold crossing

For any non-negative integer `len`, `flight_brain::growth_warning_due(len)` is true if and only if `len > 10_000` and `len % 10_000 == 1`. For any sequence of N pushes (N >= 0) into a fresh `FlightBrain`, the total number of growth warnings observed equals `max(0, (N - 1) / 10_000)`.

**Validates: Requirements 13.1, 13.2**

### Property 7: Seeding the ReaderIndex is idempotent and order-independent with respect to Bus events

For any set of committed storage records and any subset of their corresponding `RangeUpdate` events applied in any order, seeding a `ReaderIndex` from the full set of storage range entries and then applying that subset of events (in that order) yields a map equal to the one produced by applying all the storage range entries as events directly, and equal to the storage's own range map restricted to seeded/applied sequence numbers.

**Validates: Requirements 12.1, 12.2**

### Property 8: Published bus events match the storage engine's own record of each booking

For any sequence of bookings (varying passenger name, seat, and amount), every `BusEvent::RangeUpdate { seq, offset, length }` published by the Flight booking handler equals the `(offset, length)` the `StorageEngine`'s range map actually holds for that `seq`, and a `ReaderIndex` fed only by the published events ends up equal to the `StorageEngine`'s range map.

**Validates: Requirements 11.1, 11.2, 11.3, 11.4**

### Property 9: UTC timestamp formatting matches known vectors and is monotonic

For the fixed vectors `SystemTime::UNIX_EPOCH` -> `"1970-01-01T00:00:00.000Z"`, the leap day instant for `2024-02-29T12:00:00.000Z`, and `2026-11-28T18:45:15.123Z`, `logger::format_utc` returns exactly that string. For any two `SystemTime` values `a <= b`, `format_utc(a) <= format_utc(b)` under lexicographic string ordering.

**Validates: Requirements 1.2**

## Error Handling

All fallible paths funnel into `AppError`:

- **Guard rejections** (`app_id.rs`) construct `AppError` directly as the `FromRequestParts::Rejection`.
- **Storage failures** (`WalError`) convert via `From<WalError> for AppError` to `STORAGE_WRITE_FAILED`/500; the booking handler still returns 200 for the narrower cases of publish failure and read-back failure (Req 9.1, 9.2), which are warnings, not `AppError`s, because the write itself already committed.
- **Voice failures** (`VoiceError`) convert via `From<VoiceError> for AppError` into the matching code (`AUDIO_EMPTY`, `AUDIO_UNSUPPORTED`, `NO_SPEECH`, `VOICE_PROVIDER_FAILED`); the existing `voice_error_response` helper in `handlers.rs` is replaced by this `From` impl.
- **Axum framework rejections** (invalid JSON, body-too-large, unsupported media type, unknown route, wrong method) never construct `AppError` — they produce Axum's default response, which `blackbox_layer` detects (no `ErrorMarker` extension) and rebuilds into the right envelope, discarding the original body so no request content is echoed back or logged.
- **Panics** inside a handler are caught by `catch_unwind` in `blackbox_layer`; the panic hook (installed once at startup) has already logged the message/location/thread/request-id at `error`, so the middleware only needs to render the 500 `INTERNAL_ERROR` envelope — it never re-logs or re-derives panic text, keeping panic payloads out of the client response.
- **Startup failures** (listener bind, `axum::serve`, `StorageEngine::new`) are logged at `error` through the installed logger (not only `eprintln!`) before `std::process::exit(1)`, with no `.unwrap()`/`.expect()` on any of these paths.
- **Logging-infrastructure failures** (FileSink open/write/rotate errors) never propagate as `AppError` and never stop request handling — they downgrade to a single stdout-only warning per failure streak, logged outside the normal `log` pipeline to avoid recursively trying to log a logging failure.

## Testing Strategy

**Unit tests** (direct, no router):
- `sanitize::escape_control` / `client_value`: specific examples (empty string, newline, tab, DEL, already-short string, exactly-256, 257 chars) plus Property 1.
- `logger::format_record` / `format_utc`: specific examples for field placement and the three known timestamp vectors, plus Properties 2 and 9.
- `context::is_valid_request_id` / `generate_request_id` / `resolve_request_id`: examples for empty, too-long, bad-charset, and a valid reused header, plus Property 3.
- `file_sink::FileSink`: examples for first write (no rotation), exceeding `max_bytes` (rotation), exceeding `max_files` (oldest deleted), and a simulated write failure followed by a successful retry (not a property — discrete failure/recovery sequence), plus Property 5 driven with `proptest` over a vector of line lengths and small `max_bytes`/`max_files`.
- `flight_brain::growth_warning_due`: boundary examples (10_000, 10_001, 20_000, 20_001) plus Property 6; a concurrent-push example test (50 threads) asserts the total warning count and no deadlock.
- `error::render_envelope`: Property 4 driven with `proptest` over `ErrorCode` (via a `prop_oneof!`/enum strategy) and app.
- `reader_index::seed`: example for seeding into an index that already has bus-delivered entries, plus Property 7.
- Flight booking + storage integration: Property 8, generating random `(passenger_name, seat, amount)` sequences against a real temp-dir `StorageEngine` and `ReaderIndex`.

All property tests use `proptest` with a minimum of 256 cases and are tagged with a comment referencing the design property, e.g.:
```rust
// Feature: black-box-recorder, Property 6: growth_warning_due fires exactly at each 10_000 threshold crossing
```

**Integration tests** (through `build_router` / `with_blackbox`):
- One `MemorySink`, installed once per test process via `blackbox::test_support::capture() -> Arc<MemorySink>` guarded by a `std::sync::OnceLock` (because `log::set_logger` is process-global and can only be installed once); each test sends a unique `X-Request-Id` and filters `capture().records()` on `req=<that id>` to isolate its own log lines from other tests running in the same process.
- Per-row table test over the Requirement 6 code table: for each row, drive the real router to the failure, assert status, `error.code`, and envelope shape for the appropriate app.
- Panic test: `with_blackbox(routes(state).route("/ghost/__panic", get(|| async { panic!("boom") })))`; assert a 500 envelope with a request id and that the body does not contain `"boom"`; then assert a second request on the same router returns 200 (server keeps serving).
- Sensitive-data test: one request with a valid Flight signature, a booking body containing a passenger name, one Ghost voice upload, one Ghost text query, and a path containing `%0A`; assert the captured records for that request's id contain none of the literal sensitive values and no raw control characters (only their escaped/length-logged forms).
- `FailingBus` test for Req 9.1: inject a bus whose `publish` always errors; assert the booking still returns 200 and a warning naming the seq was logged.
- Read-back-failure test for Req 9.2: assert `raw_file_data` is `null` and a warning was logged, booking still 200.
- Subscriber lag/close test for Req 9.3: drive the subscriber with a channel that reports `Lagged(n)` then `Closed`; assert a warning containing `n` followed by continued operation, then an error log and task exit on `Closed`.
- Startup recovery summary test for Req 9.4: build a directory with a snapshot and a WAL tail, call the startup sequence, assert one info log with the expected counts/flags.
- Restart/reader-index test for Req 12.4: write bookings, drop the engine, rebuild via the same startup seeding function used in `main.rs`, issue a Ghost read for a pre-restart id, assert 200.
- Identity-token banner test for Req 8.2: assert the token strings appear in stdout capture (or the `println!` call site) but never in `MemorySink`/`FileSink` records.

**Regression**: all 110 existing tests keep passing; only assertions that read a plain-text response body are updated to parse the new JSON envelope. `storage.rs`'s existing `append` signature is preserved as a thin wrapper over `append_record`, so no existing storage test needs to change.

## Known Limitations

- `ReaderIndex::apply_event(Checkpoint { last_seq })` prunes entries with `seq <= last_seq`, even though `master.dat` still holds those records — this is a latent gap in existing code. Nothing in the current system publishes a `Checkpoint` event today, so it is not triggered in practice; fixing it is out of scope for this feature.
- A reader's sequence numbers missed during a subscriber lag (`Lagged(n)`) remain unreadable via `/ghost/read/:id` until the process restarts, because startup seeding (Req 12) is the only resynchronization mechanism; there is no live re-sync of the `ReaderIndex` from storage after a lag.
