# Implementation Plan: Reader Index Sync Fixes

## Overview

Fix two Ghost read-path data-loss bugs in `C:\Users\Admin\OneDrive\Documents\Skeleton\switch_server` (Rust). First, `ReaderIndex::apply_event` stops pruning on `Checkpoint`. Second, the subscriber re-seeds the index from storage after a `Lagged` error, using the same seed function as startup. Only `reader_index.rs`, `subscriber.rs` and `main.rs` change. Every leaf task leaves the crate compiling with 0 warnings. Property tests are required, not optional.

## Tasks

- [x] 1. Make Checkpoint a no-op in ReaderIndex
  - [x] 1.1 Remove pruning from `apply_event` and fix the existing test
    - In `reader_index.rs`, make the `BusEvent::Checkpoint { .. }` arm a no-op with the explanatory comment from the design. Add no field that records `last_seq`.
    - Rename `test_checkpoint_prunes_old_entries` to `checkpoint_keeps_all_entries`. Assert entries 1 to 3 all remain after `Checkpoint { last_seq: 2 }`.
    - _Requirements: 1.1, 1.2, 5.1, 5.3, 5.4, 5.5_

  - [x] 1.2 Write property test for Checkpoint retention
    - **Property 1: Checkpoint never removes entries**
    - In `reader_index.rs`, seed a fresh index with random `IndexEntry` values and snapshot the map. Apply a `Checkpoint` with a random `last_seq` and assert the snapshot is unchanged. Use at least 100 cases.
    - Tag it `Feature: reader-index-sync-fixes, Property 1: Checkpoint never removes entries`.
    - **Validates: Requirements 1.1**

- [x] 2. Unify seeding and add lag recovery in the subscriber
  - [x] 2.1 Move the seed function into `subscriber.rs`
    - Add `pub fn seed_reader_index_for(query, index, reason: &str) -> usize`. It reads `query.range_entries()`, calls `index.seed`, and logs `entries` and `added` at info level with the reason.
    - Add a thin `pub fn seed_reader_index(query, index)` wrapper that calls it with `"startup"`.
    - Remove the old implementation from `main.rs` and replace it with `pub use subscriber::seed_reader_index;`. Keep the startup call site and the existing startup test working unchanged.
    - _Requirements: 2.4, 4.1, 5.2, 5.3, 5.5, 5.7_

  - [x] 2.2 Add `QueryStorage` to the subscriber and resync on `Lagged`
    - Add a `query: QueryStorage` parameter to `spawn_subscriber` and `run_subscriber`.
    - On `Lagged(missed)`, log a warning containing `missed` and "re-syncing from storage". Then await a private `resync` that runs `seed_reader_index_for(.., "after lag")` through `spawn_blocking`. Log a `JoinError` at error level and continue the loop.
    - Leave `Closed` handling as it is (error log, then break).
    - Update the `spawn_subscriber` call in `main.rs` to pass `query_storage.clone()`.
    - Make only the signature-level call-site edits in the existing subscriber tests, including `test_subscriber_updates_index_async`. In `lag_is_logged_and_survived_then_close_stops_the_task`, make the minimal edit that compiles. Task 3.1 rewrites its assertions.
    - Use `parking_lot` only, with no `unwrap` or `expect` outside tests and no new crates.
    - _Requirements: 2.1, 2.2, 2.3, 2.5, 2.6, 4.2, 5.2, 5.3, 5.4, 5.5, 5.7_

- [x] 3. Test lag recovery
  - [x] 3.1 Update the lag test to use real storage and assert full recovery
    - Rewrite `lag_is_logged_and_survived_then_close_stops_the_task` with a `tempdir` `StorageEngine` and `CommandStorage`.
    - Append several records and publish their `RangeUpdate`s on a capacity-2 `InMemoryBus` before spawning the subscriber, which forces a lag.
    - Assert every appended seq is in the index with the correct offset and length.
    - Keep the WARN assertion, with the updated text, and the ERROR `bus closed` assertion.
    - _Requirements: 2.1, 2.3, 2.4, 2.6, 3.1, 3.2, 3.3, 5.1_

  - [x] 3.2 Add an example test for the Checkpoint info log
    - In `subscriber.rs`, send a `Checkpoint { last_seq }` through the subscriber. Assert that an info log contains the event and its `last_seq`, and that the existing index entries remain.
    - _Requirements: 1.1, 1.3_

  - [x] 3.3 Write property test for lag recovery
    - **Property 2: Lag recovery is complete**
    - In `subscriber.rs`, generate random records and append them through a real `CommandStorage` on a `tempdir` `StorageEngine`. Publish their `RangeUpdate`s on a capacity-2 bus before running the subscriber, and give it time to process the lag. Assert the `ReaderIndex` snapshot equals `QueryStorage::range_entries()`.
    - Use 32 cases because each case does real file I/O.
    - Tag it `Feature: reader-index-sync-fixes, Property 2: Lag recovery is complete`.
    - **Validates: Requirements 2.2, 2.3, 3.1, 3.2, 3.3, 4.2**

- [x] 4. Final checkpoint - Ensure all tests pass
  - Run `cargo build` and `cargo test` in `switch_server`. Both must produce 0 warnings. All 166 existing tests must pass, with the two allowed assertion changes, plus the new tests.
  - Ensure all tests pass, ask the user if questions arise.
  - _Requirements: 5.1, 5.2, 5.3, 5.6, 5.7_

## Notes

- Property tests (1.2, 3.3) are required and are not marked optional.
- Tasks 1.1 and 2.1 to 2.2 touch the same files as later tasks, so they sit in separate waves.
- Task 2.2 includes the mechanical call-site edits so the crate compiles after the signature change.

## Task Dependency Graph

```json
{
  "waves": [
    { "id": 0, "tasks": ["1.1"] },
    { "id": 1, "tasks": ["1.2", "2.1"] },
    { "id": 2, "tasks": ["2.2"] },
    { "id": 3, "tasks": ["3.1"] },
    { "id": 4, "tasks": ["3.2"] },
    { "id": 5, "tasks": ["3.3"] },
    { "id": 6, "tasks": ["4"] }
  ]
}
```
