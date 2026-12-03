use crate::bus::{BusEvent, RangeUpdateBus};
use crate::cqrs_storage::QueryStorage;
use crate::reader_index::{IndexEntry, ReaderIndex};
use std::sync::Arc;
use tokio::sync::broadcast::{error::RecvError, Receiver};
use tokio::task::JoinHandle;

/// Fills the Ghost reader index from storage at startup, so records written
/// before a restart are readable at once. Returns how many entries were added.
pub fn seed_reader_index(query: &QueryStorage, index: &ReaderIndex) -> usize {
    seed_reader_index_for(query, index, "startup")
}

/// Copies every committed record in storage into the index. Existing entries
/// are never changed: a record's offset and length are fixed once written, so
/// a bus event and storage always agree.
fn seed_reader_index_for(query: &QueryStorage, index: &ReaderIndex, reason: &str) -> usize {
    let entries: Vec<(u64, IndexEntry)> = query
        .range_entries()
        .into_iter()
        .map(|(seq, e)| (seq, IndexEntry { offset: e.offset, length: e.length }))
        .collect();
    let added = index.seed(&entries);
    log::info!(
        "ghost reader index seeded from storage ({}): entries={} added={}",
        reason,
        entries.len(),
        added
    );
    added
}

/// Spawns the background task that keeps the Ghost reader index in sync
/// with the bus for as long as the bus exists.
pub fn spawn_subscriber(
    bus: Arc<dyn RangeUpdateBus>,
    index: Arc<ReaderIndex>,
    query: QueryStorage,
) -> JoinHandle<()> {
    let rx = bus.subscribe();
    tokio::spawn(run_subscriber(rx, index, query))
}

/// Applies bus events to the reader index. After a lag the index is re-seeded
/// from storage, so no committed record stays unreadable. The loop only ends
/// when the bus is closed.
pub async fn run_subscriber(mut rx: Receiver<BusEvent>, index: Arc<ReaderIndex>, query: QueryStorage) {
    log::info!("ghost subscriber: listening for bus events");
    loop {
        match rx.recv().await {
            Ok(event) => {
                index.apply_event(&event);
                match event {
                    BusEvent::RangeUpdate { seq, .. } => {
                        log::debug!("ghost subscriber: synced seq={}", seq);
                    }
                    BusEvent::Checkpoint { last_seq } => {
                        log::info!(
                            "ghost subscriber: checkpoint through seq={}; reader index unchanged",
                            last_seq
                        );
                    }
                }
            }
            Err(RecvError::Lagged(missed)) => {
                log::warn!(
                    "ghost subscriber: lagged and missed {} bus events; re-syncing the reader index from storage",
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

/// Re-seeds the index from storage on the blocking pool (it locks the storage
/// engine and copies the whole range map), and waits for it to finish before
/// the next event is received.
///
/// Every dropped event's record was committed before it was published, and
/// the lag is reported after the drop, so storage already holds all of them.
async fn resync(query: &QueryStorage, index: &Arc<ReaderIndex>) {
    let query = query.clone();
    let index = index.clone();
    let task = tokio::task::spawn_blocking(move || seed_reader_index_for(&query, &index, "after lag"));
    if let Err(e) = task.await {
        log::error!("ghost subscriber: re-sync from storage failed ({}); continuing with bus events", e);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus::InMemoryBus;
    use crate::cqrs_storage::CommandStorage;
    use crate::storage::StorageEngine;
    use parking_lot::Mutex;
    use proptest::prelude::*;
    use std::collections::BTreeMap;
    use tokio::time::{sleep, timeout, Duration};

    fn storage(dir: &std::path::Path) -> (CommandStorage, QueryStorage) {
        let engine = Arc::new(Mutex::new(StorageEngine::new(dir).unwrap()));
        (CommandStorage::new(engine.clone()), QueryStorage::new(engine))
    }

    /// Appends one record and publishes its real location, as the booking handler does.
    fn book(cmd: &CommandStorage, bus: &InMemoryBus, data: &str) -> u64 {
        let outcome = cmd.append("flight", data).unwrap();
        bus.publish(BusEvent::RangeUpdate { seq: outcome.seq, offset: outcome.offset, length: outcome.length })
            .unwrap();
        outcome.seq
    }

    fn storage_map(query: &QueryStorage) -> BTreeMap<u64, IndexEntry> {
        query
            .range_entries()
            .into_iter()
            .map(|(seq, e)| (seq, IndexEntry { offset: e.offset, length: e.length }))
            .collect()
    }

    /// Polls until the index matches storage or the deadline passes.
    async fn wait_for_index(index: &ReaderIndex, query: &QueryStorage) -> bool {
        for _ in 0..100 {
            if index.snapshot() == storage_map(query) {
                return true;
            }
            sleep(Duration::from_millis(20)).await;
        }
        false
    }

    #[tokio::test]
    async fn test_subscriber_updates_index_async() {
        let dir = tempfile::tempdir().unwrap();
        let (_, query) = storage(dir.path());
        let bus = Arc::new(InMemoryBus::new(10));
        let index = ReaderIndex::new();
        spawn_subscriber(bus.clone(), index.clone(), query);

        bus.publish(BusEvent::RangeUpdate { seq: 1, offset: 100, length: 50 }).unwrap();
        sleep(Duration::from_millis(50)).await;

        let entry = index.get(1).unwrap();
        assert_eq!(entry.offset, 100);
        assert_eq!(entry.length, 50);
    }

    #[tokio::test]
    async fn lag_is_logged_and_recovered_then_close_stops_the_task() {
        let sink = crate::blackbox::test_support::capture();
        let dir = tempfile::tempdir().unwrap();
        let (cmd, query) = storage(dir.path());
        let bus = InMemoryBus::new(2);
        let rx = bus.subscribe();
        let index = ReaderIndex::new();

        // Capacity is 2, so 5 bookings before the task runs make it lag by 3.
        let seqs: Vec<u64> = (1..=5).map(|i| book(&cmd, &bus, &format!("P{} -> Seat {}A", i, i))).collect();
        let seen_before = sink.records().len();
        let handle = tokio::spawn(run_subscriber(rx, index.clone(), query.clone()));

        // Every booking is readable, including the three whose events were dropped.
        assert!(wait_for_index(&index, &query).await, "index did not recover: {:?}", index.snapshot());
        for seq in &seqs {
            assert!(index.get(*seq).is_some(), "seq {} missing after lag", seq);
        }
        // The lag is reported before the 2 buffered events are received, so the
        // re-seed finds an empty index and adds all 5 records.
        let records = sink.records().split_off(seen_before);
        assert!(records.iter().any(|l| l.contains("WARN") && l.contains("missed 3 bus events")));
        assert!(records.iter().any(|l| l.contains("seeded from storage (after lag): entries=5 added=5")));

        // Still syncing from the bus after the lag.
        let next = book(&cmd, &bus, "P6 -> Seat 6A");
        assert!(wait_for_index(&index, &query).await);
        assert!(index.get(next).is_some());

        // Dropping the only sender closes the bus and ends the task.
        drop(bus);
        timeout(Duration::from_secs(2), handle).await.expect("task should stop").unwrap();
        assert!(sink.records().iter().any(|l| l.contains("ERROR") && l.contains("bus closed")));
    }

    #[tokio::test]
    async fn checkpoint_event_is_logged_and_keeps_entries() {
        let sink = crate::blackbox::test_support::capture();
        let dir = tempfile::tempdir().unwrap();
        let (cmd, query) = storage(dir.path());
        let bus = Arc::new(InMemoryBus::new(10));
        let index = ReaderIndex::new();
        spawn_subscriber(bus.clone(), index.clone(), query.clone());
        sleep(Duration::from_millis(20)).await;

        let first = book(&cmd, &bus, "A -> Seat 1A");
        let second = book(&cmd, &bus, "B -> Seat 2B");
        bus.publish(BusEvent::Checkpoint { last_seq: 987_654 }).unwrap();
        sleep(Duration::from_millis(50)).await;

        assert!(index.get(first).is_some() && index.get(second).is_some());
        assert!(sink.records().iter().any(|l| l.contains(" INFO ") && l.contains("checkpoint through seq=987654")));
    }

    // Feature: reader-index-sync-fixes, Property 2: Lag recovery is complete
    // 32 cases, not 256: every case appends real records with fsyncs.
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(32))]
        #[test]
        fn prop_lag_recovery_is_complete(capacity in 1usize..4, bookings in 1usize..10) {
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            let dir = tempfile::tempdir().unwrap();
            let (cmd, query) = storage(dir.path());
            let bus = InMemoryBus::new(capacity);
            let rx = bus.subscribe();
            let index = ReaderIndex::new();

            for i in 0..bookings {
                book(&cmd, &bus, &format!("P{} -> Seat {}", i, i));
            }
            let recovered = rt.block_on(async {
                tokio::spawn(run_subscriber(rx, index.clone(), query.clone()));
                wait_for_index(&index, &query).await
            });
            prop_assert!(recovered, "capacity={} bookings={} index={:?}", capacity, bookings, index.snapshot());
            prop_assert_eq!(index.snapshot(), storage_map(&query));
        }
    }
}