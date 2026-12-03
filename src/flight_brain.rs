use parking_lot::RwLock;
use std::ptr::NonNull;

#[derive(Debug, Clone, PartialEq)]
pub struct TransactionRecord {
    pub tx_id: u64,
    pub amount: f64,
    pub timestamp: u64,
    pub payload: String,
}

struct Node {
    record: TransactionRecord,
    prev: Option<NonNull<Node>>,
    next: Option<NonNull<Node>>,
}

pub struct FlightBrainList {
    head: Option<NonNull<Node>>,
    tail: Option<NonNull<Node>>,
    len: usize,
}

unsafe impl Send for FlightBrainList {}
unsafe impl Sync for FlightBrainList {}

impl FlightBrainList {
    pub fn new() -> Self {
        Self { head: None, tail: None, len: 0 }
    }

    pub fn push_back(&mut self, record: TransactionRecord) {
        let node = Box::new(Node { record, prev: self.tail, next: None });
        let ptr = Some(unsafe { NonNull::new_unchecked(Box::into_raw(node)) });
        match self.tail {
            Some(t) => unsafe { (*t.as_ptr()).next = ptr; },
            None => { self.head = ptr; }
        }
        self.tail = ptr;
        self.len += 1;
    }

    pub fn push_front(&mut self, record: TransactionRecord) {
        let node = Box::new(Node { record, prev: None, next: self.head });
        let ptr = Some(unsafe { NonNull::new_unchecked(Box::into_raw(node)) });
        match self.head {
            Some(h) => unsafe { (*h.as_ptr()).prev = ptr; },
            None => { self.tail = ptr; }
        }
        self.head = ptr;
        self.len += 1;
    }

    pub fn pop_front(&mut self) -> Option<TransactionRecord> {
        let h = self.head?;
        let node = unsafe { Box::from_raw(h.as_ptr()) };
        self.head = node.next;
        match self.head {
            Some(nh) => unsafe { (*nh.as_ptr()).prev = None; },
            None => { self.tail = None; }
        }
        self.len -= 1;
        Some(node.record)
    }

    pub fn pop_back(&mut self) -> Option<TransactionRecord> {
        let t = self.tail?;
        let node = unsafe { Box::from_raw(t.as_ptr()) };
        self.tail = node.prev;
        match self.tail {
            Some(nt) => unsafe { (*nt.as_ptr()).next = None; },
            None => { self.head = None; }
        }
        self.len -= 1;
        Some(node.record)
    }

    pub fn len(&self) -> usize { self.len }
    pub fn is_empty(&self) -> bool { self.len == 0 }

    /// Up to `limit` of the newest transactions, newest first, walking the
    /// list from the tail by its `prev` links. Nothing is removed.
    pub fn recent(&self, limit: usize) -> Vec<TransactionRecord> {
        let mut records = Vec::with_capacity(limit.min(self.len));
        let mut cursor = self.tail;
        while let Some(ptr) = cursor {
            if records.len() >= limit {
                break;
            }
            // SAFETY: every node was made by `push_*` and is freed only by
            // `pop_*` or `drop`, which need `&mut self`. This `&self` borrow
            // keeps the list unchanged while the pointers are followed.
            let node = unsafe { ptr.as_ref() };
            records.push(node.record.clone());
            cursor = node.prev;
        }
        records
    }
}

impl Drop for FlightBrainList {
    fn drop(&mut self) {
        while self.pop_front().is_some() {}
    }
}

/// Nothing removes transactions from the list, so it can only grow. A warning
/// is logged when it first passes this size and again every time it grows by
/// another step (at 10,001, 20,001, 30,001, ...).
pub const GROWTH_WARN_STEP: usize = 10_000;

/// True for exactly one length per step crossed.
pub fn growth_warning_due(len: usize) -> bool {
    len > GROWTH_WARN_STEP && len % GROWTH_WARN_STEP == 1
}

/// Logs the growth warning. Called after the list lock is released.
fn warn_if_growing(len: usize) {
    if growth_warning_due(len) {
        log::warn!(
            "FlightBrain length={} has passed {}; nothing removes entries, so it is growing without bound",
            len,
            len - 1
        );
    }
}

pub struct FlightBrain {
    inner: RwLock<FlightBrainList>,
}

impl FlightBrain {
    pub fn new() -> Self {
        Self { inner: RwLock::new(FlightBrainList::new()) }
    }

    pub fn push_back(&self, r: TransactionRecord) {
        let len = {
            let mut list = self.inner.write();
            list.push_back(r);
            list.len()
        };
        warn_if_growing(len);
    }

    pub fn push_front(&self, r: TransactionRecord) {
        let len = {
            let mut list = self.inner.write();
            list.push_front(r);
            list.len()
        };
        warn_if_growing(len);
    }
    pub fn pop_front(&self) -> Option<TransactionRecord> { self.inner.write().pop_front() }
    pub fn pop_back(&self) -> Option<TransactionRecord> { self.inner.write().pop_back() }
    pub fn len(&self) -> usize { self.inner.read().len() }
    pub fn is_empty(&self) -> bool { self.inner.read().is_empty() }

    /// Up to `limit` of the newest transactions, newest first.
    pub fn recent(&self, limit: usize) -> Vec<TransactionRecord> { self.inner.read().recent(limit) }
}

impl Default for FlightBrain {
    fn default() -> Self { Self::new() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::thread;

    fn tx(id: u64) -> TransactionRecord {
        TransactionRecord { tx_id: id, amount: id as f64, timestamp: 1, payload: format!("p{}", id) }
    }

    #[test]
    fn recent_lists_newest_first_up_to_the_limit_and_removes_nothing() {
        let brain = FlightBrain::new();
        assert!(brain.recent(5).is_empty());
        for id in 1..=5 {
            brain.push_back(tx(id));
        }
        let ids = |limit| brain.recent(limit).iter().map(|t| t.tx_id).collect::<Vec<_>>();
        assert_eq!(ids(3), vec![5, 4, 3]);
        assert_eq!(ids(100), vec![5, 4, 3, 2, 1]);
        assert!(ids(0).is_empty());
        assert_eq!(brain.len(), 5);
        // A push_front is the oldest, so it is the last one listed.
        brain.push_front(tx(0));
        assert_eq!(ids(100), vec![5, 4, 3, 2, 1, 0]);
        assert_eq!(brain.pop_back().unwrap().tx_id, 5);
        assert_eq!(ids(2), vec![4, 3]);
    }
    #[test]
    fn test_flight_brain_push_pop() {
        let brain = FlightBrain::new();
        assert!(brain.is_empty());

        brain.push_back(TransactionRecord { tx_id: 1, amount: 100.0, timestamp: 1000, payload: "Seat 1A".into() });
        brain.push_back(TransactionRecord { tx_id: 2, amount: 250.5, timestamp: 1001, payload: "Seat 2B".into() });
        assert_eq!(brain.len(), 2);

        let front = brain.pop_front().unwrap();
        assert_eq!(front.tx_id, 1);
        let back = brain.pop_back().unwrap();
        assert_eq!(back.tx_id, 2);
        assert!(brain.is_empty());
    }

    #[test]
    fn test_flight_brain_thread_safety() {
        let brain = Arc::new(FlightBrain::new());
        let mut handles = vec![];

        for i in 0..50 {
            let b = brain.clone();
            handles.push(thread::spawn(move || {
                b.push_back(TransactionRecord {
                    tx_id: i,
                    amount: i as f64 * 10.0,
                    timestamp: i as u64,
                    payload: format!("Tx {}", i),
                });
            }));
        }

        for h in handles { h.join().unwrap(); }
        assert_eq!(brain.len(), 50);

        let mut count = 0;
        while brain.pop_front().is_some() { count += 1; }
        assert_eq!(count, 50);
        assert!(brain.is_empty());
    }
}

#[cfg(test)]
mod growth_tests {
    use super::*;
    use proptest::prelude::*;
    use std::sync::Arc;
    use std::thread;

    fn tx(i: usize) -> TransactionRecord {
        TransactionRecord { tx_id: i as u64, amount: 0.0, timestamp: 0, payload: String::new() }
    }

    fn warnings_at(len: usize) -> usize {
        let needle = format!("FlightBrain length={} ", len);
        crate::blackbox::test_support::capture()
            .records()
            .iter()
            .filter(|l| l.contains(" WARN ") && l.contains(&needle))
            .count()
    }

    #[test]
    fn threshold_boundaries() {
        assert!(!growth_warning_due(10_000));
        assert!(growth_warning_due(10_001));
        assert!(!growth_warning_due(10_002));
        assert!(!growth_warning_due(20_000));
        assert!(growth_warning_due(20_001));
        assert!(!growth_warning_due(1));
    }

    // One test so no other test pushes this far while counts are checked.
    #[test]
    fn warns_once_per_crossing_sequentially_and_concurrently() {
        crate::blackbox::test_support::capture();

        let brain = FlightBrain::new();
        for i in 0..10_001 {
            brain.push_back(tx(i));
        }
        assert_eq!(warnings_at(10_001), 1);

        // 4 threads x 5,001 pushes = 20,004: crosses 10,001 and 20,001 once each.
        let shared = Arc::new(FlightBrain::new());
        let handles: Vec<_> = (0..4)
            .map(|t| {
                let brain = shared.clone();
                thread::spawn(move || {
                    for i in 0..5_001 {
                        if i % 2 == 0 { brain.push_back(tx(t * 10_000 + i)) } else { brain.push_front(tx(t * 10_000 + i)) }
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        assert_eq!(shared.len(), 20_004);
        assert_eq!(warnings_at(10_001), 2);
        assert_eq!(warnings_at(20_001), 1);
    }

    // Feature: black-box-recorder, Property 6: FlightBrain growth warning fires exactly at each threshold crossing
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]
        #[test]
        fn prop_due_matches_definition(len in 0usize..1_000_000) {
            prop_assert_eq!(growth_warning_due(len), len > 10_000 && (len - 1) % 10_000 == 0);
        }

        #[test]
        fn prop_warning_count_over_n_pushes(n in 0usize..60_000) {
            let count = (1..=n).filter(|&len| growth_warning_due(len)).count();
            prop_assert_eq!(count, n.saturating_sub(1) / 10_000);
        }
    }
}
