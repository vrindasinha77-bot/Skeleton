use crate::bus::BusEvent;
use parking_lot::RwLock;
use std::collections::btree_map::Entry;
use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexEntry {
    pub offset: u64,
    pub length: u64,
}

/// ReaderIndex is the read-side map used by the Ghost app.
/// It is updated asynchronously via the message bus.
pub struct ReaderIndex {
    // We use BTreeMap to keep sequence numbers ordered
    map: RwLock<BTreeMap<u64, IndexEntry>>,
}

impl ReaderIndex {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            map: RwLock::new(BTreeMap::new()),
        })
    }
    
    /// Process an event from the bus.
    pub fn apply_event(&self, event: &BusEvent) {
        match event {
            BusEvent::RangeUpdate { seq, offset, length } => {
                let mut map = self.map.write();
                map.insert(*seq, IndexEntry { offset: *offset, length: *length });
            }
            BusEvent::Checkpoint { .. } => {
                // A checkpoint truncates wal.log only. snapshot.bin holds the
                // whole range map and master.dat is never truncated, so every
                // record stays readable and nothing is removed here.
            }
        }
    }

    pub fn get(&self, seq: u64) -> Option<IndexEntry> {
        let map = self.map.read();
        map.get(&seq).cloned()
    }

    /// Adds entries recovered from storage at startup. Existing keys are left
    /// alone, so an entry a bus event already delivered is never overwritten.
    /// Returns how many entries were added.
    pub fn seed(&self, entries: &[(u64, IndexEntry)]) -> usize {
        let mut map = self.map.write();
        let mut added = 0;
        for (seq, entry) in entries {
            if let Entry::Vacant(slot) = map.entry(*seq) {
                slot.insert(entry.clone());
                added += 1;
            }
        }
        added
    }

    #[cfg(test)]
    pub fn snapshot(&self) -> BTreeMap<u64, IndexEntry> {
        self.map.read().clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_range_update_inserts_entry() {
        let index = ReaderIndex::new();
        let event = BusEvent::RangeUpdate { seq: 1, offset: 100, length: 50 };
        
        index.apply_event(&event);
        
        let entry = index.get(1).unwrap();
        assert_eq!(entry.offset, 100);
        assert_eq!(entry.length, 50);
    }

    #[test]
    fn checkpoint_keeps_all_entries() {
        let index = ReaderIndex::new();

        index.apply_event(&BusEvent::RangeUpdate { seq: 1, offset: 0, length: 10 });
        index.apply_event(&BusEvent::RangeUpdate { seq: 2, offset: 10, length: 10 });
        index.apply_event(&BusEvent::RangeUpdate { seq: 3, offset: 20, length: 10 });

        // master.dat still holds seq 1 and 2 after a checkpoint, so they stay readable.
        index.apply_event(&BusEvent::Checkpoint { last_seq: 2 });

        assert_eq!(index.get(1), Some(IndexEntry { offset: 0, length: 10 }));
        assert_eq!(index.get(2), Some(IndexEntry { offset: 10, length: 10 }));
        assert_eq!(index.get(3), Some(IndexEntry { offset: 20, length: 10 }));
    }

    // Feature: reader-index-sync-fixes, Property 1: Checkpoint never removes entries
    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(256))]
        #[test]
        fn prop_checkpoint_never_removes_entries(
            entries in proptest::collection::btree_map(0u64..1_000, (0u64..100_000, 1u64..500), 0..50),
            last_seq in proptest::prelude::any::<u64>(),
        ) {
            let index = ReaderIndex::new();
            let seeded: Vec<(u64, IndexEntry)> = entries
                .iter()
                .map(|(&seq, &(offset, length))| (seq, IndexEntry { offset, length }))
                .collect();
            index.seed(&seeded);
            let before = index.snapshot();
            index.apply_event(&BusEvent::Checkpoint { last_seq });
            proptest::prop_assert_eq!(index.snapshot(), before);
        }
    }

    #[test]
    fn seed_never_overwrites_bus_delivered_entries() {
        let index = ReaderIndex::new();
        index.apply_event(&BusEvent::RangeUpdate { seq: 2, offset: 50, length: 5 });
        let added = index.seed(&[
            (1, IndexEntry { offset: 0, length: 10 }),
            (2, IndexEntry { offset: 999, length: 999 }),
        ]);
        assert_eq!(added, 1);
        assert_eq!(index.get(1), Some(IndexEntry { offset: 0, length: 10 }));
        assert_eq!(index.get(2), Some(IndexEntry { offset: 50, length: 5 }));
        assert_eq!(index.seed(&[(1, IndexEntry { offset: 0, length: 10 })]), 0);
    }

    // Feature: black-box-recorder, Property 7: Seeding the ReaderIndex is idempotent and order-independent with respect to Bus events
    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(256))]
        #[test]
        fn prop_seed_then_events_equals_storage(
            sizes in proptest::collection::btree_map(1u64..500, 1u64..200, 0..40),
            picks in proptest::collection::vec(proptest::prelude::any::<proptest::sample::Index>(), 0..60),
        ) {
            // Storage layout: records packed back to back in seq order.
            let mut offset = 0;
            let storage: Vec<(u64, IndexEntry)> = sizes
                .iter()
                .map(|(&seq, &length)| {
                    let entry = IndexEntry { offset, length };
                    offset += length;
                    (seq, entry)
                })
                .collect();

            let index = ReaderIndex::new();
            index.seed(&storage);
            index.seed(&storage);
            if !storage.is_empty() {
                // Bus events for any records, in any order, with repeats.
                for pick in &picks {
                    let (seq, entry) = &storage[pick.index(storage.len())];
                    index.apply_event(&BusEvent::RangeUpdate { seq: *seq, offset: entry.offset, length: entry.length });
                }
            }
            let expected: BTreeMap<u64, IndexEntry> = storage.into_iter().collect();
            proptest::prop_assert_eq!(index.snapshot(), expected);
        }
    }

    #[test]
    fn test_unknown_seq_returns_none() {
        let index = ReaderIndex::new();
        assert!(index.get(99).is_none());
    }
}