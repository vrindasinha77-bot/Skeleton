# Design Document

## Overview

This document covers Day 5 of Pillar 5 (The Connector) for the Switch Server. The goal is to wire the existing WAL-backed `StorageEngine` into real Axum handlers under a strict CQRS discipline, introduce a `RangeUpdateBus` async trait backed first by an in-memory `tokio::sync::broadcast` channel, and establish the query-side `Reader_Index` maintained by a background `Subscriber_Task`.

The two apps hosted by the Switch Server divide along command/query lines:

- **Flight** (command side): writes through `StorageEngine::append()`, receives a real booking payload from the HTTP request body, and publishes a `RangeUpdate` event on the bus after each committed write.
- **Ghost** (query side): is completely read-only, holds a `Reader_Index` populated exclusively by consuming bus events, and serves records by sequence number without touching the write-side index.

The bus is initially an in-memory `tokio::sync::broadcast` channel (zero external dependencies) with a documented swap path to real Redis Pub/Sub via the same trait.

The `master.dat` record format `[ID] | [APP] | [DATA]\n` is a critical invariant and is not modified by this feature.

---

## Architecture

### Module Map

The feature introduces four new source files and modifies three existing ones.

```
src/
  main.rs              ← MODIFIED: wires new AppState fields, spawns Subscriber_Task
  handlers.rs          ← MODIFIED: Flight handler uses Command_Storage + publishes event;
                                   Ghost handler added, uses Query_Storage
  app_id.rs            ← UNCHANGED
  storage.rs           ← UNCHANGED (StorageEngine is consumed through view types)
  range_map.rs         ← UNCHANGED
  wal_entry.rs         ← UNCHANGED
  wal_writer.rs        ← UNCHANGED
  wal_reader.rs        ← UNCHANGED
  wal_error.rs         ← UNCHANGED
  io_backend.rs        ← UNCHANGED

  cqrs_storage.rs      ← NEW: Command_Storage and Query_Storage wrapper types
  bus.rs               ← NEW: RangeUpdateBus trait, BusEvent, BusError, InMemoryBus
  reader_index.rs      ← NEW: ReaderIndex type (thin RwLock wrapper + load-from-snapshot)
  subscriber.rs        ← NEW: Subscriber_Task (spawned tokio task)
```

### Write Path (Flight)

```
HTTP POST /flight/book
  │  X-App-Id: flight:<sig>
  ▼
AppId extractor (HMAC verify + route binding)        [app_id.rs]
  │  → AppId::Flight
  ▼
flight_book_handler(AppId, State<AppState>)           [handlers.rs]
  │
  ├─ lock StorageEngine mutex (non-async section)
  │    StorageEngine::append(app_id, payload)         [storage.rs]
  │    → seq, offset, length
  │  unlock mutex
  │
  ├─ Command_Storage::read(seq) → raw_record
  │
  ├─ bus.publish(BusEvent::RangeUpdate { seq, offset, length })
  │    └─ InMemoryBus: broadcast::Sender::send(event)
  │       └─ Subscriber_Task receives event (async)
  │
  └─ HTTP 200 { record_id: seq, raw_file_data: raw_record }
```

### Read Path (Ghost)

```
HTTP GET /ghost/read?seq=<n>
  │  X-App-Id: ghost:<sig>
  ▼
AppId extractor                                       [app_id.rs]
  │  → AppId::Ghost
  ▼
ghost_read_handler(AppId, Query<ReadParams>, State<AppState>)  [handlers.rs]
  │
  ├─ reader_index.read_lock() → check seq present
  │    present  → (offset, length)
  │    absent   → HTTP 404 Ghost error envelope
  │
  ├─ open master.dat (or use shared read handle)
  │    seek(offset), read(length) → raw bytes
  │
  └─ HTTP 200 { app: "ghost", seq, record }

                     ┌─────────────────────────────────┐
                     │        Subscriber_Task           │
                     │  (spawned in main.rs at startup) │
                     │                                  │
  InMemoryBus ──────►│  loop {                          │
  broadcast::Receiver│    match rx.recv().await {       │
                     │      RangeUpdate{seq,off,len}    │
                     │        → reader_index.write()    │
                     │             .insert(seq, entry)  │
                     │      Checkpoint{last_seq}        │
                     │        → reload from snapshot    │
                     │      Err(lagged) → log + continue│
                     │    }                             │
                     │  }                               │
                     └─────────────────────────────────┘
```

---

## Components and Interfaces

### `cqrs_storage.rs` — Storage View Types

The CQRS type segregation is enforced at compile time by wrapping the shared `Arc<Mutex<StorageEngine>>` in two distinct newtypes with different method sets.

```rust
use parking_lot::Mutex;
use std::sync::Arc;
use crate::storage::StorageEngine;
use crate::wal_error::WalError;

/// Write-capable storage view.  Injected into Flight handlers only.
/// Exposes both append() and read().
#[derive(Clone)]
pub struct CommandStorage(pub Arc<Mutex<StorageEngine>>);

impl CommandStorage {
    /// Three-phase WAL append.  Returns (seq, raw_record_string).
    pub fn append(&self, app_id: &str, data: &str) -> Result<(u64, String), WalError> {
        let mut guard = self.0.lock();
        let seq = guard.append(app_id, data)?;
        let raw = guard.read(seq).unwrap_or_default();
        Ok((seq, raw))
    }

    /// Read by sequence number.  Returns None if seq is not in the write-side index.
    pub fn read(&self, seq: u64) -> Option<String> {
        self.0.lock().read(seq)
    }
}

/// Read-only storage view.  Injected into Ghost handlers only.
/// Has no append() method — calling it is a compile error.
#[derive(Clone)]
pub struct QueryStorage {
    /// Path to master.dat; Ghost reads directly by offset+length from the
    /// Reader_Index, so it needs the file path, not a full StorageEngine handle.
    pub master_path: std::path::PathBuf,
}

impl QueryStorage {
    /// Read `length` bytes from master.dat starting at `offset`.
    pub fn read_at(&self, offset: u64, length: u64) -> std::io::Result<String> {
        use std::fs::File;
        use std::io::{Read, Seek, SeekFrom};
        let mut f = File::open(&self.master_path)?;
        f.seek(SeekFrom::Start(offset))?;
        let mut buf = vec![0u8; length as usize];
        f.read_exact(&mut buf)?;
        String::from_utf8(buf).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
    }
}
```

**Design rationale**: `QueryStorage` deliberately holds no reference to `StorageEngine`. Ghost reads from `master.dat` directly by offset+length obtained from its own `ReaderIndex`. This means the Ghost path never touches the write-side `Mutex<StorageEngine>` — zero lock contention.

### `bus.rs` — RangeUpdateBus Trait and InMemoryBus

```rust
use async_trait::async_trait;
use tokio::sync::broadcast;

/// Event variants published on the bus.
#[derive(Debug, Clone, PartialEq)]
pub enum BusEvent {
    /// Published after every committed StorageEngine::append().
    RangeUpdate {
        seq:    u64,
        offset: u64,
        length: u64,
    },
    /// Published when a checkpoint fires.  Subscribers must reload
    /// their Reader_Index from the snapshot file and discard events
    /// with seq <= last_seq.
    Checkpoint {
        last_seq: u64,
    },
}

/// Errors returned by RangeUpdateBus operations.
///
/// # Redis swap path
/// The Redis_Bus (real `redis` crate) implementation maps:
/// - `BusError::ChannelClosed` → connection lost / channel deleted
/// - `BusError::Io(e)`         → `redis::RedisError` (convert via From)
/// Publisher and subscriber call sites remain unchanged because they
/// only handle `Result<_, BusError>` — not any implementation type.
#[derive(Debug)]
pub enum BusError {
    /// The underlying channel or connection is closed.
    ChannelClosed,
    /// An I/O-level failure (serialization, network, etc.).
    Io(std::io::Error),
}

impl std::fmt::Display for BusError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BusError::ChannelClosed => write!(f, "bus channel closed"),
            BusError::Io(e) => write!(f, "bus I/O error: {}", e),
        }
    }
}

impl std::error::Error for BusError {}

/// Async Pub/Sub abstraction for cross-server RangeMap change notifications.
///
/// # Swap path to real Redis
/// Replace `InMemoryBus` with a `RedisBus` struct that implements this trait.
/// The `publish` method maps to `PUBLISH`; `subscribe` returns a `PubSubReceiver`
/// wrapper.  Handler and subscriber code is unchanged because it only
/// references `dyn RangeUpdateBus`.
#[async_trait]
pub trait RangeUpdateBus: Send + Sync {
    /// Publish `event` to all active subscribers.
    ///
    /// If no subscriber is connected, the event is silently discarded (Ok(())).
    /// If publishing fails, Err(BusError) is returned.
    async fn publish(&self, event: BusEvent) -> Result<(), BusError>;

    /// Return a new Receiver that will receive future events.
    ///
    /// Events published *before* subscribe() is called are not delivered.
    fn subscribe(&self) -> Result<Box<dyn BusReceiver + Send>, BusError>;
}

/// Receiver side of the bus — returned by RangeUpdateBus::subscribe().
#[async_trait]
pub trait BusReceiver: Send {
    /// Wait for the next event.
    ///
    /// Returns:
    /// - Ok(event)              — an event was delivered.
    /// - Err(BusError::ChannelClosed) — the sender half dropped.
    /// - Err(BusError::Io(...)) — lagged: receiver fell behind and some
    ///                            events were dropped by the broadcast channel.
    ///                            Caller should log and continue.
    async fn recv(&mut self) -> Result<BusEvent, BusError>;
}

// ── InMemoryBus ───────────────────────────────────────────────────────────────

/// Local-dev implementation of RangeUpdateBus backed by tokio::sync::broadcast.
///
/// Capacity is set to 1024.  If a subscriber falls behind by more than 1024
/// events, subsequent recv() calls return Err(BusError::Io(...)) with a "lagged"
/// message; the subscriber must reload from the snapshot and re-subscribe.
pub struct InMemoryBus {
    sender: broadcast::Sender<BusEvent>,
}

impl InMemoryBus {
    pub fn new() -> Self {
        let (sender, _) = broadcast::channel(1024);
        Self { sender }
    }
}

#[async_trait]
impl RangeUpdateBus for InMemoryBus {
    async fn publish(&self, event: BusEvent) -> Result<(), BusError> {
        // send() returns Err(SendError) only when there are zero receivers.
        // Per Requirement 3.5, that is not an error — discard silently.
        let _ = self.sender.send(event);
        Ok(())
    }

    fn subscribe(&self) -> Result<Box<dyn BusReceiver + Send>, BusError> {
        Ok(Box::new(InMemoryReceiver {
            receiver: self.sender.subscribe(),
        }))
    }
}

pub struct InMemoryReceiver {
    receiver: broadcast::Receiver<BusEvent>,
}

#[async_trait]
impl BusReceiver for InMemoryReceiver {
    async fn recv(&mut self) -> Result<BusEvent, BusError> {
        match self.receiver.recv().await {
            Ok(event) => Ok(event),
            Err(broadcast::error::RecvError::Closed) => Err(BusError::ChannelClosed),
            Err(broadcast::error::RecvError::Lagged(n)) => Err(BusError::Io(
                std::io::Error::new(
                    std::io::ErrorKind::Other,
                    format!("bus lagged: {} events dropped", n),
                ),
            )),
        }
    }
}
```

### `reader_index.rs` — Query-Side Range Map

```rust
use crate::range_map::{deserialize_snapshot, RangeMap, RangeMapEntry};
use parking_lot::RwLock;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Query-side Range Map protected by a parking_lot::RwLock.
///
/// Updated exclusively by the Subscriber_Task.  Read by Ghost handlers.
/// Never accessed by Flight handlers or the StorageEngine.
#[derive(Clone)]
pub struct ReaderIndex(pub Arc<RwLock<RangeMap>>);

impl ReaderIndex {
    /// Create an empty ReaderIndex.
    pub fn new() -> Self {
        Self(Arc::new(RwLock::new(RangeMap::new())))
    }

    /// Insert a new entry for `seq`.  Called by the Subscriber_Task.
    pub fn insert(&self, seq: u64, offset: u64, length: u64) {
        self.0.write().insert(seq, RangeMapEntry { offset, length });
    }

    /// Look up the entry for `seq`.  Returns None if not yet synced.
    pub fn get(&self, seq: u64) -> Option<RangeMapEntry> {
        self.0.read().get(&seq).cloned()
    }

    /// Reload the entire index from `snapshot_path`.
    ///
    /// Called by the Subscriber_Task on receipt of a Checkpoint event.
    /// Any seq <= last_seq is covered by the snapshot; subsequent RangeUpdate
    /// events (seq > last_seq) will fill in new entries normally.
    pub fn reload_from_snapshot(&self, snapshot_path: &Path) -> std::io::Result<u64> {
        use crate::wal_error::WalError;
        use std::fs::File;
        let mut f = File::open(snapshot_path)?;
        let (last_seq, map) = deserialize_snapshot(&mut f).map_err(|e| match e {
            WalError::IoError(io) => io,
            _ => std::io::Error::new(std::io::ErrorKind::InvalidData, "snapshot corrupt"),
        })?;
        *self.0.write() = map;
        Ok(last_seq)
    }
}
```

### `subscriber.rs` — Subscriber_Task

```rust
use crate::bus::{BusError, BusEvent, BusReceiver, RangeUpdateBus};
use crate::reader_index::ReaderIndex;
use std::path::PathBuf;
use std::sync::Arc;

/// Spawn a background task that consumes RangeUpdate events from `bus`
/// and applies them to `index`.
///
/// The task loops indefinitely, reconnecting if the channel closes
/// (Requirement 6.5).  It is intentionally fire-and-forget from main().
pub fn spawn_subscriber(
    bus: Arc<dyn RangeUpdateBus>,
    index: ReaderIndex,
    snapshot_path: PathBuf,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            match bus.subscribe() {
                Err(e) => {
                    log::error!("subscriber: failed to subscribe to bus: {}", e);
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                    continue;
                }
                Ok(mut rx) => {
                    run_receive_loop(&mut *rx, &index, &snapshot_path).await;
                    log::warn!("subscriber: channel closed; reconnecting");
                }
            }
        }
    })
}

async fn run_receive_loop(
    rx: &mut dyn BusReceiver,
    index: &ReaderIndex,
    snapshot_path: &PathBuf,
) {
    loop {
        match rx.recv().await {
            Ok(BusEvent::RangeUpdate { seq, offset, length }) => {
                index.insert(seq, offset, length);
            }
            Ok(BusEvent::Checkpoint { last_seq: _ }) => {
                match index.reload_from_snapshot(snapshot_path) {
                    Ok(last_seq) => log::info!(
                        "subscriber: reloaded Reader_Index from snapshot (last_seq={})",
                        last_seq
                    ),
                    Err(e) => log::error!("subscriber: snapshot reload failed: {}", e),
                }
            }
            Err(BusError::ChannelClosed) => {
                break; // outer loop will reconnect
            }
            Err(BusError::Io(e)) => {
                // Lagged — log and continue; do not crash.
                log::warn!("subscriber: bus lag, some events dropped: {}", e);
            }
        }
    }
}
```

### `main.rs` Changes — AppState and Startup

```rust
use crate::bus::{InMemoryBus, RangeUpdateBus};
use crate::cqrs_storage::{CommandStorage, QueryStorage};
use crate::reader_index::ReaderIndex;
use std::sync::Arc;

#[derive(Clone)]
pub struct AppState {
    /// Write-capable storage view, injected into Flight handlers.
    pub command: CommandStorage,
    /// Query-side index, injected into Ghost handlers.
    pub reader_index: ReaderIndex,
    /// Read-only file path view for Ghost direct reads.
    pub query: QueryStorage,
    /// Shared bus for publishing RangeUpdate events.
    pub bus: Arc<dyn RangeUpdateBus>,
}
```

Startup sequence in `main()`:

1. `StorageEngine::new(dir)` → recover WAL.
2. `CommandStorage(Arc::new(Mutex::new(engine)))` → command side.
3. `QueryStorage { master_path }` → ghost file view.
4. `ReaderIndex::new()` → empty; will be populated by Subscriber_Task.
5. `InMemoryBus::new()` → wrapped in `Arc<dyn RangeUpdateBus>`.
6. `spawn_subscriber(bus.clone(), reader_index.clone(), snapshot_path)`.
7. Build Axum `Router` with `AppState`, start `axum::serve`.

### `handlers.rs` Changes

**Flight write handler** (`POST /flight/book`):

```rust
pub async fn flight_book_handler(
    app_id: AppId,
    State(state): State<AppState>,
    Json(body): Json<BookingRequest>,  // replaces hardcoded value
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let policy = app_id.get_policy();
    if !policy.write_permission {
        return Err(flight_error(StatusCode::FORBIDDEN, "Write access denied"));
    }

    // Lock is acquired, work is done, lock is dropped — no .await while holding.
    let result = state.command.append("flight", &body.payload);

    let (seq, raw_record) = result.map_err(|e| {
        flight_error(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string())
    })?;

    // Publish event AFTER the write has fully committed.
    // A bus failure is non-fatal (write is already durable).
    if let Err(e) = state.bus.publish(BusEvent::RangeUpdate {
        seq,
        offset: /* obtained from CommandStorage */ 0, // see Data Models
        length: raw_record.len() as u64,
    }).await {
        log::error!("bus publish failed (write is durable): {}", e);
    }

    Ok(Json(json!({
        "status": "success",
        "app": "flight",
        "record_id": seq,
        "raw_file_data": raw_record
    })))
}
```

**Ghost read handler** (`GET /ghost/read`):

```rust
pub async fn ghost_read_handler(
    app_id: AppId,
    Query(params): Query<ReadParams>,
    State(state): State<AppState>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    // Ghost policy enforced by AppId extractor (write_permission = false).
    // No write path is reachable here.

    let entry = state.reader_index.get(params.seq).ok_or_else(|| {
        ghost_error(StatusCode::NOT_FOUND, &format!("seq {} not found", params.seq))
    })?;

    let record = state.query.read_at(entry.offset, entry.length)
        .map_err(|e| ghost_error(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()))?;

    Ok(Json(json!({
        "app": "ghost",
        "seq": params.seq,
        "record": record
    })))
}
```

Error envelope helpers:

```rust
fn flight_error(status: StatusCode, msg: &str) -> (StatusCode, Json<Value>) {
    (status, Json(json!({ "app": "flight", "error": msg })))
}

fn ghost_error(status: StatusCode, msg: &str) -> (StatusCode, Json<Value>) {
    (status, Json(json!({ "app": "ghost", "error": msg })))
}
```

---

## Data Models

### `BookingRequest`

```rust
#[derive(serde::Deserialize)]
pub struct BookingRequest {
    pub payload: String,
}
```

### `ReadParams`

```rust
#[derive(serde::Deserialize)]
pub struct ReadParams {
    pub seq: u64,
}
```

### `BusEvent` (in `bus.rs`)

| Field      | Type  | Description                                       |
|------------|-------|---------------------------------------------------|
| `seq`      | `u64` | WAL sequence number assigned by StorageEngine     |
| `offset`   | `u64` | Byte offset in `master.dat` where the record starts |
| `length`   | `u64` | Byte length of the record (including trailing `\n`) |

The `Checkpoint` variant carries only `last_seq: u64` — the highest sequence number included in the snapshot.

### `RangeMapEntry` (unchanged, in `range_map.rs`)

Already defined: `{ offset: u64, length: u64 }`. The `ReaderIndex` stores these keyed by `seq`.

### Obtaining `(offset, length)` for the BusEvent

`StorageEngine::append()` currently returns only `seq`. To publish the correct `offset` and `length`, `CommandStorage::append()` extracts them from the write-side range map immediately after the lock is released:

```rust
impl CommandStorage {
    pub fn append(&self, app_id: &str, data: &str) -> Result<AppendResult, WalError> {
        let mut guard = self.0.lock();
        let seq = guard.append(app_id, data)?;
        // Extract offset+length from the write-side range map while still locked.
        let entry = guard.range_map.get(&seq).cloned()
            .expect("range_map must contain seq after successful append");
        let raw = guard.read(seq).unwrap_or_default();
        Ok(AppendResult { seq, offset: entry.offset, length: entry.length, raw_record: raw })
        // Lock is released here — no await has been crossed.
    }
}

pub struct AppendResult {
    pub seq:        u64,
    pub offset:     u64,
    pub length:     u64,
    pub raw_record: String,
}
```

The `range_map` field on `StorageEngine` must be made `pub(crate)` to allow `CommandStorage` (in the same crate) to read it.

### Record Format Invariant

`master.dat` records are written exclusively by `StorageEngine::append()` using:

```rust
let record = format!("[{}] | [{}] | [{}]\n", seq, app_id, data);
```

This format is an unchangeable invariant of the system. Neither the bus events nor the CQRS wrappers alter or re-encode records.

---

## Correctness Properties

*A property is a characteristic or behavior that should hold true across all valid executions of a system — essentially, a formal statement about what the system should do. Properties serve as the bridge between human-readable specifications and machine-verifiable correctness guarantees.*

The core logic — record formatting, event delivery, concurrent serialization, and round-trip reads — consists of pure-ish functions over a large input space (arbitrary string pairs, arbitrary subscriber counts, arbitrary seq numbers), making property-based testing well-suited here. The project already uses `proptest` for `WalEntry` round-trip testing.

### Property 1: Record Format Invariant

*For any* non-empty `app_id` string and `data` string, appending the record through `StorageEngine::append()` and reading it back with `StorageEngine::read()` must produce a string that exactly matches the format `[{seq}] | [{app_id}] | [{data}]\n`.

**Validates: Requirements 1.1**

### Property 2: RangeUpdate Event Carries Correct Fields and Is Published Only After Commit

*For any* valid booking payload, after a successful `CommandStorage::append()`, exactly one `BusEvent::RangeUpdate` must be published whose `seq`, `offset`, and `length` match the entry returned by `StorageEngine::read(seq)` and the entry in the write-side range map. No event must appear if `append()` returns `Err`.

**Validates: Requirements 3.3, 4.1, 4.4**

### Property 3: At-Least-Once Delivery to All Active Subscribers

*For any* `BusEvent` and any number N of active subscribers (1 ≤ N ≤ 8), after `InMemoryBus::publish(event)` returns, every subscriber that called `subscribe()` before the publish must receive that event exactly once from its `BusReceiver::recv()`.

**Validates: Requirements 3.4**

### Property 4: Ghost Read Returns 404 for Every Absent Sequence Number

*For any* sequence number `seq` not present in the `ReaderIndex`, the Ghost read handler must return HTTP 404 with a JSON body containing the field `"app": "ghost"` and an `"error"` field.

**Validates: Requirements 5.4**

### Property 5: Ghost Read Round-Trip

*For any* `app_id` and `data` string pair, after a Flight write commits and the `Subscriber_Task` has processed the resulting `RangeUpdate` event, a Ghost read for the returned `seq` must return the exact record string `[{seq}] | [{app_id}] | [{data}]\n`.

**Validates: Requirements 5.5**

### Property 6: Per-App Error Envelopes

*For any* error-producing request to the Ghost or Flight endpoints (missing seq, auth failure, storage failure, malformed body), the JSON error response must contain an `"app"` field set to the endpoint's app name (`"ghost"` or `"flight"`) and an `"error"` field with a non-empty string.

**Validates: Requirements 6.3**

### Property 7: No Panics on Malformed Input

*For any* byte sequence presented as a request body to either the Ghost or Flight endpoint, the server must return an HTTP response with a 4xx or 5xx status code and must not panic or crash.

**Validates: Requirements 6.4**

### Property 8: Concurrent Appends Are Serialized

*For any* N concurrent Flight write tasks (2 ≤ N ≤ 16) each appending a unique payload, after all tasks complete: `master.dat` must contain exactly N records with no byte-level interleaving, all sequence numbers must be unique, and each record must be readable by its sequence number.

**Validates: Requirements 7.3**

---

## Error Handling

### Error Envelope Format

Every handler failure returns a typed JSON envelope, never a bare string.

```json
// Ghost errors
{ "app": "ghost", "error": "<description>" }

// Flight errors
{ "app": "flight", "error": "<description>" }
```

Error surfaces by layer:

| Layer | Error Type | Handler Response |
|-------|-----------|-----------------|
| HMAC auth failure | `(StatusCode, &'static str)` from `AppId` extractor | 401 Unauthorized |
| Route/identity mismatch | `(StatusCode, &'static str)` | 403 Forbidden |
| Policy check (Ghost write) | `AppPolicy::write_permission = false` | 403 Forbidden |
| Storage append failure | `WalError` | 500 Flight envelope |
| Ghost seq not found | `ReaderIndex::get() = None` | 404 Ghost envelope |
| Ghost file read failure | `std::io::Error` | 500 Ghost envelope |
| Bus publish failure | `BusError` | logged; write returns 200 (write is durable) |
| JSON body parse failure | Axum extractor rejection | 422 Unprocessable Entity |

### No Panics

The following inputs must never cause a panic:

- Missing or malformed `X-App-Id` header (handled by extractor).
- Request body that is not valid UTF-8 JSON (handled by Axum `Json` extractor rejection).
- Bus channel closed (handled by `Subscriber_Task` reconnect loop).
- `StorageEngine::append()` returning `Err` (handled by `?` chain, returns 500).
- Ghost read for a seq not yet synced (handled by `Option::None` → 404).

### Subscriber_Task Fault Tolerance

The `Subscriber_Task` follows a "log and continue" policy for all recoverable errors:

- **Lagged receiver** (`BusError::Io("lagged: N events dropped")`): log warning, continue. The index may be temporarily stale; Ghost reads for unsynced seq values return 404 and become available on the next request after the index catches up.
- **Checkpoint event with corrupt snapshot**: log error, retain existing index (do not corrupt).
- **Channel closed** (`BusError::ChannelClosed`): log warning, break inner loop, reconnect.

---

## Testing Strategy

### Dependency Additions

The new request extractors use `serde::Deserialize` derive. `Cargo.toml` must add:

```toml
serde = { version = "1", features = ["derive"] }
```

(`serde_json` alone does not provide the derive macro.)

### Unit Tests

Each new module has a `#[cfg(test)]` section covering:

**`bus.rs`**:
- `InMemoryBus::publish` with zero subscribers returns `Ok(())`.
- `InMemoryBus::publish` with one subscriber delivers the event.
- `InMemoryBus` subscriber that falls behind receives `BusError::Io` on lag.
- `BusError` display messages are non-empty.

**`reader_index.rs`**:
- `get()` on empty index returns `None`.
- `insert()` then `get()` returns the same entry.
- `reload_from_snapshot()` on a valid snapshot replaces the index.
- `reload_from_snapshot()` on a missing file returns `Err`.

**`cqrs_storage.rs`**:
- `CommandStorage::append()` returns a correct `AppendResult`.
- `QueryStorage::read_at()` returns the exact bytes written to master.dat.
- `QueryStorage` does not have an `append()` method (compile-time — verified structurally).

**`subscriber.rs`**:
- Subscriber_Task processes a `RangeUpdate` and inserts it into the index.
- Subscriber_Task processes a `Checkpoint` and reloads the index.
- Subscriber_Task logs and continues on a lagged receiver error.
- Subscriber_Task reconnects after channel closure.

**`handlers.rs`**:
- Ghost handler returns 403 when called with a Flight `X-App-Id`.
- Flight handler returns 403 when called with a Ghost `X-App-Id`.
- Ghost handler returns 404 for unknown seq (index empty).
- Flight handler returns 500 on storage failure (fault injection via `FaultIoBackend`).
- Flight handler returns 500 but writes remain durable when bus publish fails.
- Ghost and Flight error responses contain the correct `"app"` envelope field.

### Property Tests

The project uses `proptest 1.x`. All property tests run a minimum of **256 cases** (matching the existing `wal_entry.rs` configuration).

Each test is tagged with:
```rust
// Feature: cqrs-redis-connector, Property N: <property text>
```

| Property | proptest Strategy | What is verified |
|----------|------------------|-----------------|
| P1: Record format | `(any::<String>(), any::<String>())` filtered to non-empty | `read(seq)` matches `format!("[{}] | [{}] | [{}]\n", seq, app_id, data)` |
| P2: Event fields after commit | Same as P1 | Published event `(seq, offset, length)` matches range map entry; no event on `Err` |
| P3: At-least-once delivery | `(1usize..=8, any::<BusEvent>())` | Every subscriber receives event exactly once |
| P4: 404 for absent seq | `any::<u64>()` with empty index | Ghost handler returns 404 with `"app": "ghost"` |
| P5: Ghost round-trip | `(non_empty_string, non_empty_string)` | Ghost read returns exact record after index sync |
| P6: Error envelopes | Generated error inputs per endpoint | Response JSON has `"app"` and non-empty `"error"` |
| P7: No panics | `any::<Vec<u8>>()` as body | Returns 4xx/5xx; no panic |
| P8: Concurrent appends | `(2usize..=16)` spawn count | N unique records in master.dat, N unique seqs, all readable |

### Fault Injection Tests

The existing `FaultIoBackend` in `io_backend.rs` is reused. New fault injection scenarios:

1. **Bus publish failure**: a mock `RangeUpdateBus` that returns `Err(BusError::ChannelClosed)` from `publish()`. Verify: `flight_book_handler` returns HTTP 200; master.dat contains the record; zero events reach any subscriber.
2. **Ghost read with file I/O failure**: `QueryStorage::read_at()` on a deleted or unreadable `master.dat`. Verify: handler returns 500 Ghost error envelope.
3. **Lagged subscriber**: fill the broadcast channel past its capacity (1024 events) before the subscriber consumes. Verify: subscriber logs the lag error, then continues processing subsequent events correctly.
4. **Checkpoint reload failure**: corrupt the snapshot file, then send a `Checkpoint` event. Verify: Subscriber_Task logs the error and retains the previous index (no data loss).

### Integration Test

A single end-to-end integration test exercises the full write→sync→read flow:

1. Start a `StorageEngine`, `InMemoryBus`, `ReaderIndex`, and `Subscriber_Task` in a tempdir.
2. POST a booking via the Flight handler → assert HTTP 200.
3. Wait for the Subscriber_Task to process the event (channel recv with timeout).
4. GET the record via the Ghost handler using the returned `seq` → assert HTTP 200 and correct record content.
5. GET a non-existent seq → assert HTTP 404.
