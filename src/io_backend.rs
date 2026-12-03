use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

/// Abstracts the low-level file I/O operations used by the WAL.
///
/// Every WAL component that touches the filesystem takes an `IoBackend` as a
/// generic parameter.  Production code uses `RealIoBackend`; tests can supply
/// `FaultIoBackend` (Task 9) to simulate I/O failures at precise call sites.
///
/// # Method contract
/// Each method maps 1-to-1 to a `std::fs::File` operation and must behave
/// identically to that operation on the real implementation.
pub trait IoBackend {
    /// Open (or create) the file at `path` for reading and appending.
    ///
    /// The file is opened with `append(true)` and `read(true)` so that:
    /// - New writes always go to the end of the file (`O_APPEND`).
    /// - `WalReader` can open the same path for sequential reads via a
    ///   separate handle opened without append.
    fn open_append(path: &Path) -> io::Result<Self>
    where
        Self: Sized;

    /// Open (or create) the file at `path` for reading and writing (no
    /// append mode).  Used by `WalReader` and recovery helpers that need
    /// to seek freely.
    fn open_readwrite(path: &Path) -> io::Result<Self>
    where
        Self: Sized;

    /// Write all bytes in `buf` at the current cursor position, retrying
    /// partial writes until every byte is written or an error occurs.
    fn write_all(&mut self, buf: &[u8]) -> io::Result<()>;

    /// Read exactly `buf.len()` bytes into `buf`.  Returns
    /// `ErrorKind::UnexpectedEof` if the file ends before the buffer is
    /// filled.
    fn read_exact(&mut self, buf: &mut [u8]) -> io::Result<()>;

    /// Move the file cursor to `pos`.
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64>;

    /// Flush all OS-level buffers for this file to durable storage.
    /// Equivalent to `File::sync_all`.
    fn fsync(&mut self) -> io::Result<()>;

    /// Truncate or extend the file to exactly `size` bytes.
    /// Equivalent to `File::set_len`.
    #[allow(dead_code)]
    fn set_len(&mut self, size: u64) -> io::Result<()>;

    /// Return the current size of the file in bytes.
    fn file_len(&mut self) -> io::Result<u64>;
}

// ── RealIoBackend ─────────────────────────────────────────────────────────────

/// Production implementation of `IoBackend` backed by `std::fs::File`.
pub struct RealIoBackend {
    file: File,
}

impl IoBackend for RealIoBackend {
    fn open_append(path: &Path) -> io::Result<Self> {
        let file = OpenOptions::new()
            .append(true)
            .read(true)
            .create(true)
            .open(path)?;
        Ok(Self { file })
    }

    fn open_readwrite(path: &Path) -> io::Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .open(path)?;
        Ok(Self { file })
    }

    fn write_all(&mut self, buf: &[u8]) -> io::Result<()> {
        self.file.write_all(buf)
    }

    fn read_exact(&mut self, buf: &mut [u8]) -> io::Result<()> {
        self.file.read_exact(buf)
    }

    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.file.seek(pos)
    }

    fn fsync(&mut self) -> io::Result<()> {
        self.file.sync_all()
    }

    fn set_len(&mut self, size: u64) -> io::Result<()> {
        self.file.set_len(size)
    }

    fn file_len(&mut self) -> io::Result<u64> {
        // Seek to the end to read the length without an extra stat call.
        let pos = self.file.seek(SeekFrom::End(0))?;
        Ok(pos)
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::SeekFrom;
    use tempfile::NamedTempFile;

    /// Helper: create a `RealIoBackend` over a fresh temporary file opened in
    /// read-write mode (not append), so tests can seek freely.
    fn rw_backend() -> (RealIoBackend, NamedTempFile) {
        let tmp = NamedTempFile::new().expect("tempfile");
        let backend = RealIoBackend::open_readwrite(tmp.path()).expect("open_readwrite");
        (backend, tmp)
    }

    #[test]
    fn open_append_creates_file_if_missing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("new_wal.log");
        assert!(!path.exists());
        let _b = RealIoBackend::open_append(&path).expect("open_append");
        assert!(path.exists());
    }

    #[test]
    fn open_readwrite_creates_file_if_missing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("new_rw.log");
        assert!(!path.exists());
        let _b = RealIoBackend::open_readwrite(&path).expect("open_readwrite");
        assert!(path.exists());
    }

    #[test]
    fn write_all_and_read_exact_round_trip() {
        let (mut b, _tmp) = rw_backend();
        let data = b"hello WAL";

        b.write_all(data).expect("write_all");
        b.seek(SeekFrom::Start(0)).expect("seek");

        let mut buf = vec![0u8; data.len()];
        b.read_exact(&mut buf).expect("read_exact");

        assert_eq!(&buf, data);
    }

    #[test]
    fn read_exact_returns_unexpected_eof_on_short_file() {
        let (mut b, _tmp) = rw_backend();
        b.write_all(b"short").expect("write_all");
        b.seek(SeekFrom::Start(0)).expect("seek");

        // Try to read more bytes than exist.
        let mut buf = vec![0u8; 100];
        let err = b.read_exact(&mut buf).expect_err("should fail");
        assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof);
    }

    #[test]
    fn seek_positions_cursor_correctly() {
        let (mut b, _tmp) = rw_backend();
        b.write_all(b"abcdefgh").expect("write_all");

        // Seek to byte 4 and read 4 bytes.
        b.seek(SeekFrom::Start(4)).expect("seek");
        let mut buf = [0u8; 4];
        b.read_exact(&mut buf).expect("read_exact");
        assert_eq!(&buf, b"efgh");
    }

    #[test]
    fn fsync_succeeds_on_real_file() {
        let (mut b, _tmp) = rw_backend();
        b.write_all(b"sync me").expect("write_all");
        b.fsync().expect("fsync");
    }

    #[test]
    fn set_len_truncates_file() {
        let (mut b, _tmp) = rw_backend();
        b.write_all(b"truncate this content").expect("write_all");

        b.set_len(8).expect("set_len");
        let len = b.file_len().expect("file_len");
        assert_eq!(len, 8);
    }

    #[test]
    fn file_len_reflects_written_bytes() {
        let (mut b, _tmp) = rw_backend();
        assert_eq!(b.file_len().expect("file_len"), 0);

        b.write_all(b"twelve bytes").expect("write_all");
        assert_eq!(b.file_len().expect("file_len"), 12);
    }
}

// ── FaultIoBackend ────────────────────────────────────────────────────────────

/// Test-only fault-injection backend.
///
/// Wraps a `RealIoBackend` and intercepts specific operations based on a
/// `FileRole` and a bitmask of armed failure points.  When a failure point
/// fires it returns `Err(io::Error::new(io::ErrorKind::Other, "injected fault"))`.
///
/// Available failure points (bitmask constants):
/// - `FAIL_ON_FSYNC_WAL`         — `fsync()` on a `Wal`-role backend fails.
/// - `FAIL_ON_WRITE_MASTER`      — `write_all()` on a `Master`-role backend fails.
/// - `FAIL_ON_FSYNC_MASTER`      — `fsync()` on a `Master`-role backend fails.
/// - `FAIL_ON_CHECKPOINT_FSYNC`  — `fsync()` on a `Snapshot`-role backend fails.
#[cfg(test)]
pub mod fault_backend {
    use super::*;
    use std::sync::atomic::{AtomicU8, Ordering};

    /// Which file a `FaultIoBackend` instance is operating on.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum FileRole {
        Wal      = 0,
        Master   = 1,
        Snapshot = 2,
    }

    pub const FAIL_ON_FSYNC_WAL:        u8 = 0b0001;
    pub const FAIL_ON_WRITE_MASTER:     u8 = 0b0010;
    pub const FAIL_ON_FSYNC_MASTER:     u8 = 0b0100;
    pub const FAIL_ON_CHECKPOINT_FSYNC: u8 = 0b1000;

    /// A `FaultIoBackend` delegates all operations to a `RealIoBackend` unless
    /// a failure point is armed and the backend's `FileRole` matches.
    pub struct FaultIoBackend {
        inner: RealIoBackend,
        role:  AtomicU8,
        armed: AtomicU8,
    }

    impl FaultIoBackend {
        /// Set the file role for this backend instance.
        pub fn set_role(&self, role: FileRole) {
            self.role.store(role as u8, Ordering::SeqCst);
        }

        /// Arm one or more failure points (bitmask OR of the `FAIL_*` constants).
        pub fn arm(&self, points: u8) {
            let prev = self.armed.load(Ordering::SeqCst);
            self.armed.store(prev | points, Ordering::SeqCst);
        }

        /// Disarm all failure points.
        pub fn disarm(&self) {
            self.armed.store(0, Ordering::SeqCst);
        }

        fn role_is(&self, role: FileRole) -> bool {
            self.role.load(Ordering::SeqCst) == role as u8
        }

        fn is_armed(&self, point: u8) -> bool {
            self.armed.load(Ordering::SeqCst) & point != 0
        }

        fn injected_fault() -> io::Error {
            io::Error::new(io::ErrorKind::Other, "injected fault")
        }
    }

    impl IoBackend for FaultIoBackend {
        fn open_append(path: &Path) -> io::Result<Self> {
            Ok(Self {
                inner: RealIoBackend::open_append(path)?,
                role:  AtomicU8::new(FileRole::Wal as u8),
                armed: AtomicU8::new(0),
            })
        }

        fn open_readwrite(path: &Path) -> io::Result<Self> {
            Ok(Self {
                inner: RealIoBackend::open_readwrite(path)?,
                role:  AtomicU8::new(FileRole::Wal as u8),
                armed: AtomicU8::new(0),
            })
        }

        fn write_all(&mut self, buf: &[u8]) -> io::Result<()> {
            if self.role_is(FileRole::Master) && self.is_armed(FAIL_ON_WRITE_MASTER) {
                return Err(Self::injected_fault());
            }
            self.inner.write_all(buf)
        }

        fn read_exact(&mut self, buf: &mut [u8]) -> io::Result<()> {
            self.inner.read_exact(buf)
        }

        fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
            self.inner.seek(pos)
        }

        fn fsync(&mut self) -> io::Result<()> {
            if self.role_is(FileRole::Wal)      && self.is_armed(FAIL_ON_FSYNC_WAL)        { return Err(Self::injected_fault()); }
            if self.role_is(FileRole::Master)   && self.is_armed(FAIL_ON_FSYNC_MASTER)     { return Err(Self::injected_fault()); }
            if self.role_is(FileRole::Snapshot) && self.is_armed(FAIL_ON_CHECKPOINT_FSYNC) { return Err(Self::injected_fault()); }
            self.inner.fsync()
        }

        fn set_len(&mut self, size: u64) -> io::Result<()> {
            self.inner.set_len(size)
        }

        fn file_len(&mut self) -> io::Result<u64> {
            self.inner.file_len()
        }
    }

    // ── Tests ──────────────────────────────────────────────────────────────────

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::io_backend::IoBackend;
        use tempfile::tempdir;

        fn make_backend(dir: &tempfile::TempDir, name: &str) -> FaultIoBackend {
            let path = dir.path().join(name);
            FaultIoBackend::open_readwrite(&path).unwrap()
        }

        #[test]
        fn armed_fsync_wal_fails_on_wal_role() {
            let dir = tempdir().unwrap();
            let mut b = make_backend(&dir, "wal.log");
            b.set_role(FileRole::Wal);
            b.arm(FAIL_ON_FSYNC_WAL);
            let err = b.fsync().unwrap_err();
            assert_eq!(err.to_string(), "injected fault");
        }

        #[test]
        fn armed_fsync_wal_does_not_affect_master_role() {
            let dir = tempdir().unwrap();
            let mut b = make_backend(&dir, "master.dat");
            b.set_role(FileRole::Master);
            b.arm(FAIL_ON_FSYNC_WAL);
            b.fsync().expect("must not fail on Master when WAL fsync is armed");
        }

        #[test]
        fn armed_write_master_fails_on_master_role() {
            let dir = tempdir().unwrap();
            let mut b = make_backend(&dir, "master.dat");
            b.set_role(FileRole::Master);
            b.arm(FAIL_ON_WRITE_MASTER);
            let err = b.write_all(b"data").unwrap_err();
            assert_eq!(err.to_string(), "injected fault");
        }

        #[test]
        fn armed_write_master_does_not_affect_wal_role() {
            let dir = tempdir().unwrap();
            let mut b = make_backend(&dir, "wal.log");
            b.set_role(FileRole::Wal);
            b.arm(FAIL_ON_WRITE_MASTER);
            b.write_all(b"ok").expect("must not fail on WAL when Master write is armed");
        }

        #[test]
        fn armed_fsync_master_fails_on_master_role() {
            let dir = tempdir().unwrap();
            let mut b = make_backend(&dir, "master.dat");
            b.set_role(FileRole::Master);
            b.arm(FAIL_ON_FSYNC_MASTER);
            let err = b.fsync().unwrap_err();
            assert_eq!(err.to_string(), "injected fault");
        }

        #[test]
        fn armed_checkpoint_fsync_fails_on_snapshot_role() {
            let dir = tempdir().unwrap();
            let mut b = make_backend(&dir, "snapshot.tmp");
            b.set_role(FileRole::Snapshot);
            b.arm(FAIL_ON_CHECKPOINT_FSYNC);
            let err = b.fsync().unwrap_err();
            assert_eq!(err.to_string(), "injected fault");
        }

        #[test]
        fn disarm_restores_normal_behaviour() {
            let dir = tempdir().unwrap();
            let mut b = make_backend(&dir, "wal.log");
            b.set_role(FileRole::Wal);
            b.arm(FAIL_ON_FSYNC_WAL);
            b.fsync().unwrap_err();
            b.disarm();
            b.fsync().expect("fsync must succeed after disarm");
        }

        #[test]
        fn multiple_failure_points_armed_simultaneously() {
            let dir = tempdir().unwrap();
            let mut b = make_backend(&dir, "master.dat");
            b.set_role(FileRole::Master);
            b.arm(FAIL_ON_WRITE_MASTER | FAIL_ON_FSYNC_MASTER);
            b.write_all(b"x").unwrap_err();
            b.fsync().unwrap_err();
        }

        #[test]
        fn unarmed_backend_behaves_normally() {
            let dir = tempdir().unwrap();
            let mut b = make_backend(&dir, "test.dat");
            b.set_role(FileRole::Wal);
            // No arm() call — all operations must succeed.
            b.write_all(b"hello world").expect("write");
            b.seek(std::io::SeekFrom::Start(0)).expect("seek");
            let mut buf = vec![0u8; 11];
            b.read_exact(&mut buf).expect("read");
            assert_eq!(&buf, b"hello world");
            b.fsync().expect("fsync");
            assert_eq!(b.file_len().expect("file_len"), 11);
        }
    }
}
