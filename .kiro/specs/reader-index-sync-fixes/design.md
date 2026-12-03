# Design Document

## Overview

Two bugs in the Ghost read path lose data: `ReaderIndex::apply_event` prunes entries on `Checkpoint` even though their records still exist in `master.dat`, and `run_subscriber` logs a `Lagged` error but never recovers the missed `RangeUpdate`s, leaving those records unreadable until restart. This design removes the prune, and adds a lag-triggered re-seed that reuses the existing startup `Seed_Function` so the two code paths cannot diverge.

## Architecture

```mermaid
flowchart TD
    A[Bus event received] --> B{Event type}
    B -->|RangeUpdate| C[index.apply_event: insert]
    B -->|Checkpoint| D[index.apply_event: no-op, log info]
    A -->|RecvError::Lagged n| E[log warn: missed n, re-sync from storage follows]
    E --> F[spawn_blocking: seed_reader_index_for query index after lag]
    F -->|Ok| G[seed function already logged entries/added]
    F -->|JoinError| H[log error, continue loop]
    A -->|RecvError::Closed| I[log error, stop loop]
```

The subscriber loop, `ReaderIndex`, and the single seed function are the only components that change. `StorageEngine`, `CommandStorage`, `QueryStorage`, and the `master.dat`/WAL format are untouched (Requirement 5.6).

## Components and Interfaces

### `reader_index.rs`

```rust
pub fn apply_event(&self, event: &BusEvent) {
    match event {
        BusEvent::RangeUpdate { seq, offset, length } => {
            let mut map = self.map.write();
            map.insert(*seq, IndexEntry { offset: *offset, length: *length });
        }
        BusEvent::Checkpoint { .. } => {
            // A checkpoint only means the WAL was truncated; every record it
            // covers is already durable in the snapshot and master.dat, and
            // QueryStorage::read serves records directly from master.dat by
            // offset/length. Pruning here would make committed records
            // unreadable for no storage benefit, so this is a deliberate
            // no-op. The Subscriber still logs the event (see below).
        }
    }
}
```

No new field is added; `IndexEntry` and the struct are otherwise unchanged. `ReaderIndex::seed` keeps its existing insert-if-absent semantics (`reader_index.rs`, `seed`), which the re-seed path depends on.

### `subscriber.rs`

```rust
/// Seeds `index` from `query`'s full range map, logging why it ran.
/// The single function used at startup and after a lag, so the two
/// call sites cannot diverge (Requirement 4).
pub fn seed_reader_index_for(query: &QueryStorage, index: &ReaderIndex, reason: &str) -> usize {
    let entries: Vec<(u64, IndexEntry)> = query
        .range_entries()
        .into_iter()
        .map(|(seq, e)| (seq, IndexEntry { offset: e.offset, length: e.length }))
        .collect();
    let added = index.seed(&entries);
    log::info!(
        "ghost reader index seeded from storage ({}): entries={} added={}",
        reason, entries.len(), added
    );
    added
}

/// Startup seeding. Kept as a thin wrapper so main.rs's call site reads the
/// same as before.
pub fn seed_reader_index(query: &QueryStorage, index: &ReaderIndex) -> usize {
    seed_reader_index_for(query, index, "startup")
}

pub fn spawn_subscriber(
    bus: Arc<dyn RangeUpdateBus>,
    index: Arc<ReaderIndex>,
    query: QueryStorage,
) -> JoinHandle<()> {
    let rx = bus.subscribe();
    tokio::spawn(run_subscriber(rx, index, query))
}

pub async fn run_subscriber(
    mut rx: Receiver<BusEvent>,
    index: Arc<ReaderIndex>,
    query: QueryStorage,
) {
    loop {
        match rx.recv().await {
            Ok(event) => { /* unchanged: apply_event + debug/info log */ }
            Err(RecvError::Lagged(missed)) => {
                log::warn!(
                    "ghost subscriber: lagged and missed {} bus events; re-syncing from storage",
                    missed
                );
                resync(&query, &index).await;
            }
            Err(RecvError::Closed) => {
                log::error!("ghost subscriber: bus closed; the reader index will no longer sync");
                break;
            }
        }
    }
}

/// Runs the seed function on the blocking pool and awaits it before the
/// loop reads the next bus event (Requirement 2.3). The seed function logs
/// its own entries/added counts; a join failure is logged here and does not
/// stop the loop (Requirement 2.5).
async fn resync(query: &QueryStorage, index: &Arc<ReaderIndex>) {
    let query = query.clone();
    let index = index.clone();
    let result = tokio::task::spawn_blocking(move || {
        seed_reader_index_for(&query, &index, "after lag")
    })
    .await;
    if let Err(join_error) = result {
        log::error!("ghost subscriber: reseed task failed: {}", join_error);
    }
}
```

`QueryStorage` is `Clone` already (`cqrs_storage.rs`), so passing it by value into `spawn_subscriber`/`run_subscriber` and cloning it again into the blocking closure needs no new trait impls or dependencies.

### `main.rs`

```rust
pub use subscriber::seed_reader_index;
```

keeps the existing `crate::seed_reader_index` call path (and the existing startup test) working without edits, while the real implementation moves to `subscriber.rs`. The `pub use` is itself a use of the name, and `main` still calls `seed_reader_index(&query_storage, &reader_index)` at startup, so there is no unused-import warning (Requirement 5.3).

The subscriber spawn call becomes:

```rust
subscriber::spawn_subscriber(bus.clone(), reader_index.clone(), query_storage.clone());
```

No other module changes.

## Data Models

No data model changes. `IndexEntry { offset, length }`, `BusEvent::{RangeUpdate, Checkpoint}`, and `RangeMapEntry` are unchanged. The re-seed path reuses `QueryStorage::range_entries()` (`cqrs_storage.rs`), which already locks the `StorageEngine` once and returns the full `RangeMap` as `(seq, RangeMapEntry)` pairs.

## Error Handling

- **Checkpoint**: no error path; the no-op can't fail.
- **Lag**: `resync` never propagates an error to the caller. A panic inside the blocking closure surfaces as `Err(JoinError)` from `spawn_blocking`, which is logged at error level and the loop continues to the next `rx.recv()` (Requirement 2.5). `QueryStorage::range_entries` and `ReaderIndex::seed` do not return `Result`, so the only failure mode in the blocking closure is a panic.
- **Closed**: unchanged — logged at error level, loop breaks (Requirement 2.6, out of scope to change).
- No new `unwrap`/`expect` is introduced outside tests (Requirement 5.5).

## Correctness Properties

*A property is a characteristic or behavior that should hold true across all valid executions of a system—essentially, a formal statement about what the system should do.*

### Property 1: Checkpoint never removes entries

For any `ReaderIndex` contents and for any `last_seq` value, applying a `Checkpoint { last_seq }` event leaves the map's entries exactly as they were beforehand.

**Validates: Requirements 1.1**

### Property 2: Lag recovery is complete

For any set of records committed to a `StorageEngine` and any bus capacity small enough that publishing their `RangeUpdate` events before the Subscriber starts consuming causes a lag, once the Subscriber has processed that lag (including its re-seed), the `ReaderIndex` contains an entry for every committed sequence number with the offset and length matching storage — regardless of which entries, if any, the bus delivered directly before or after the lag.

**Validates: Requirements 2.2, 2.3, 3.1, 3.2, 3.3, 4.2**

### Why this holds

Every `RangeUpdate` is published only after its record is committed to storage (existing `CommandStorage::append` behavior, unchanged). A `Lagged(n)` tells the Subscriber only that it fell behind the broadcast channel's ring buffer — it never tells it *which* `n` events were dropped, so the only sound recovery is to re-read the full current range map from storage, which by construction contains every record committed up to that point, including the ones whose events were dropped. `ReaderIndex::seed` inserts a storage entry only when its `seq` is absent (`Insert_If_Absent`), so entries the bus already delivered are left untouched, and since a given `seq`'s `(offset, length)` never changes once written, a value inserted by seeding and a value that would have been inserted by the dropped event are identical — order between them cannot produce a wrong result. If a second lag happens while a re-seed is in flight, the next `Lagged` on the now-current receiver triggers another re-seed that observes storage's state at that later time, so recovery composes under repeated lags. The cost is that `range_entries()` clones the full range map under the `StorageEngine`'s lock, which blocks concurrent appends for that duration; this is acceptable because lag is expected to be rare (it only occurs when the Subscriber falls behind the bus's capacity), not on the normal per-request hot path.

## Testing Strategy

**Unit/example tests** (deterministic, specific scenarios):
- `reader_index.rs`: rename `test_checkpoint_prunes_old_entries` to `checkpoint_keeps_all_entries`, asserting entries 1–3 all remain after a `Checkpoint { last_seq: 2 }` (Requirement 5.1 names this test as allowed to change).
- `subscriber.rs`: update `lag_is_logged_and_survived_then_close_stops_the_task` (allowed to change per Requirement 5.1) to use a real `tempdir` `StorageEngine` + `CommandStorage`: append several records, publish their `RangeUpdate`s on a capacity-2 `InMemoryBus` before spawning the task (forcing a lag), then assert every appended seq is present in the index with the correct offset/length, plus the existing WARN (updated text, no longer "stay unreadable until restart") and ERROR/`bus closed` log assertions.
- `test_subscriber_updates_index_async`: update only the call site to pass a `QueryStorage` (Requirement 5.2 — signature-only change).
- Add an example test for the Checkpoint info log (Requirement 1.3) and keep the existing Closed-stops-the-loop coverage (Requirement 2.6).

**Property tests** (random inputs, ≥100 cases unless I/O cost justifies fewer):
- Property 1, `reader_index.rs`: generate a random set of `IndexEntry` values seeded into a fresh index, snapshot the map, apply a `Checkpoint` with a random `last_seq`, assert the snapshot is unchanged. Minimum 100 cases (pure in-memory, cheap).
- Property 2, `subscriber.rs`: generate a random set of records, append them through a real `CommandStorage`/`tempdir` `StorageEngine`, publish their `RangeUpdate`s on a capacity-2 bus before running the subscriber, run the subscriber long enough to process the lag, then assert the `ReaderIndex` snapshot equals `QueryStorage::range_entries()`. Use 32 cases rather than 100+: each case performs real file I/O and fsyncs through `StorageEngine`, so 100+ cases would make the suite noticeably slower for marginal extra coverage beyond what 32 randomized cases already give the insert-if-absent/offset-equality logic.

Both new property tests are tagged `Feature: reader-index-sync-fixes, Property N: <text>` per the project's existing proptest convention (see `reader_index.rs`'s existing Property 7 tag).

All 166 pre-existing tests must keep passing except the two named exceptions; every other existing test changes only at call sites that gained the new `QueryStorage` parameter.
