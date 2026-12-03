use crate::range_map::RangeMapEntry;
use crate::storage::{AppendOutcome, StorageEngine};
use crate::wal_error::WalError;
use parking_lot::Mutex;
use std::sync::Arc;

/// Write side (Flight). The only type with `append`.
#[derive(Clone)]
pub struct CommandStorage {
    inner: Arc<Mutex<StorageEngine>>,
    #[cfg(test)]
    faults: Arc<TestFaults>,
}

impl CommandStorage {
    pub fn new(engine: Arc<Mutex<StorageEngine>>) -> Self {
        Self {
            inner: engine,
            #[cfg(test)]
            faults: Arc::default(),
        }
    }

    /// Appends under a single lock acquisition, so the returned seq, offset
    /// and length all describe the same committed record.
    pub fn append(&self, app_id: &str, data: &str) -> Result<AppendOutcome, WalError> {
        if self.append_fault() {
            return Err(WalError::IoError(std::io::Error::other("injected append fault")));
        }
        self.inner.lock().append_record(app_id, data)
    }

    pub fn read(&self, id: u64) -> Option<String> {
        if self.read_fault() {
            return None;
        }
        self.inner.lock().read(id)
    }

    #[cfg(test)]
    pub fn faults(&self) -> &TestFaults {
        &self.faults
    }

    #[cfg(test)]
    fn append_fault(&self) -> bool {
        self.faults.fail_appends.load(std::sync::atomic::Ordering::SeqCst)
    }

    #[cfg(not(test))]
    fn append_fault(&self) -> bool {
        false
    }

    #[cfg(test)]
    fn read_fault(&self) -> bool {
        self.faults.fail_reads.load(std::sync::atomic::Ordering::SeqCst)
    }

    #[cfg(not(test))]
    fn read_fault(&self) -> bool {
        false
    }
}

/// Switches that make `CommandStorage` fail on purpose in tests.
#[cfg(test)]
#[derive(Default)]
pub struct TestFaults {
    pub fail_appends: std::sync::atomic::AtomicBool,
    pub fail_reads: std::sync::atomic::AtomicBool,
}

/// Read side (Ghost). Has no `append`, so Ghost code cannot write.
#[derive(Clone)]
pub struct QueryStorage {
    inner: Arc<Mutex<StorageEngine>>,
}

impl QueryStorage {
    pub fn new(engine: Arc<Mutex<StorageEngine>>) -> Self {
        Self { inner: engine }
    }

    pub fn read(&self, id: u64) -> Option<String> {
        self.inner.lock().read(id)
    }

    /// Every committed `(seq, offset, length)`, used to seed the Ghost index.
    pub fn range_entries(&self) -> Vec<(u64, RangeMapEntry)> {
        self.inner.lock().range_entries()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn command_storage_can_append_and_read() {
        let dir = tempdir().unwrap();
        let engine = StorageEngine::new(dir.path()).unwrap();
        let cmd = CommandStorage::new(Arc::new(Mutex::new(engine)));

        let outcome = cmd.append("flight", "Booked seat 1A").unwrap();
        let record = cmd.read(outcome.seq).unwrap();

        assert!(record.contains("Booked seat 1A"));
        assert_eq!(outcome.length, record.len() as u64);
    }

    #[test]
    fn query_storage_can_read() {
        let dir = tempdir().unwrap();
        let shared_engine = Arc::new(Mutex::new(StorageEngine::new(dir.path()).unwrap()));
        let cmd = CommandStorage::new(shared_engine.clone());
        let query = QueryStorage::new(shared_engine.clone());

        let outcome = cmd.append("ghost", "I am sad").unwrap();
        let record = query.read(outcome.seq).unwrap();

        assert!(record.contains("I am sad"));
    }

    #[test]
    fn append_outcome_matches_the_range_map() {
        let dir = tempdir().unwrap();
        let shared_engine = Arc::new(Mutex::new(StorageEngine::new(dir.path()).unwrap()));
        let cmd = CommandStorage::new(shared_engine.clone());
        let query = QueryStorage::new(shared_engine);

        let first = cmd.append("flight", "A -> Seat 1A").unwrap();
        let second = cmd.append("flight", "B -> Seat 2B").unwrap();

        assert_eq!(first.offset, 0);
        assert_eq!(second.offset, first.length);
        let entries = query.range_entries();
        assert_eq!(entries.len(), 2);
        for outcome in [first, second] {
            let (_, entry) = entries.iter().find(|(seq, _)| *seq == outcome.seq).unwrap();
            assert_eq!((entry.offset, entry.length), (outcome.offset, outcome.length));
        }
    }
}