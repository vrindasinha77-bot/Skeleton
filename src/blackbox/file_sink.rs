//! `blackbox.log` with size-based rotation.

use super::logger::{format_record, format_utc};
use super::sink::{LogSink, StdoutSink};
use log::Level;
use parking_lot::Mutex;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::PathBuf;
use std::time::SystemTime;

/// Name of the live log file inside the data directory.
pub const LOG_FILE_NAME: &str = "blackbox.log";

struct Inner {
    file: Option<File>,
    size: u64,
    /// True while writes are failing, so the warning is printed once per streak.
    failing: bool,
}

/// Appends records to `blackbox.log`. When the next record would push the
/// file past `max_bytes`, the file is renamed to `blackbox.log.1` (older
/// files shift up, the oldest beyond `max_files` is deleted) and a new file
/// is started. Each record is written whole to exactly one file.
pub struct FileSink {
    dir: PathBuf,
    max_bytes: u64,
    max_files: u32,
    inner: Mutex<Inner>,
}

impl FileSink {
    pub fn new(dir: impl Into<PathBuf>, max_bytes: u64, max_files: u32) -> Self {
        Self {
            dir: dir.into(),
            max_bytes,
            max_files,
            inner: Mutex::new(Inner { file: None, size: 0, failing: false }),
        }
    }

    fn live_path(&self) -> PathBuf {
        self.dir.join(LOG_FILE_NAME)
    }

    fn rotated_path(&self, n: u32) -> PathBuf {
        self.dir.join(format!("{}.{}", LOG_FILE_NAME, n))
    }

    fn ensure_open(&self, inner: &mut Inner) -> io::Result<()> {
        if inner.file.is_none() {
            let file = OpenOptions::new().create(true).append(true).open(self.live_path())?;
            inner.size = file.metadata()?.len();
            inner.file = Some(file);
        }
        Ok(())
    }

    fn rotate(&self, inner: &mut Inner) -> io::Result<()> {
        // Close the handle first: Windows cannot rename an open file.
        inner.file = None;
        if self.max_files == 0 {
            fs::remove_file(self.live_path())?;
        } else {
            let oldest = self.rotated_path(self.max_files);
            if oldest.exists() {
                fs::remove_file(&oldest)?;
            }
            for n in (1..self.max_files).rev() {
                let from = self.rotated_path(n);
                if from.exists() {
                    fs::rename(&from, self.rotated_path(n + 1))?;
                }
            }
            fs::rename(self.live_path(), self.rotated_path(1))?;
        }
        inner.size = 0;
        self.ensure_open(inner)
    }

    fn try_write(&self, inner: &mut Inner, line: &str) -> io::Result<()> {
        self.ensure_open(inner)?;
        let needed = line.len() as u64 + 1;
        if inner.size > 0 && inner.size + needed > self.max_bytes {
            self.rotate(inner)?;
        }
        let mut buf = Vec::with_capacity(line.len() + 1);
        buf.extend_from_slice(line.as_bytes());
        buf.push(b'\n');
        let file = inner
            .file
            .as_mut()
            .ok_or_else(|| io::Error::other("log file is not open"))?;
        file.write_all(&buf)?;
        inner.size += needed;
        Ok(())
    }
}

impl LogSink for FileSink {
    fn write_line(&self, line: &str) {
        let mut inner = self.inner.lock();
        match self.try_write(&mut inner, line) {
            Ok(()) => inner.failing = false,
            Err(e) => {
                // Drop the handle so the next write reopens (and retries rotation).
                inner.file = None;
                if !inner.failing {
                    inner.failing = true;
                    // Straight to stdout: going through `log` here would recurse.
                    let msg = format!(
                        "cannot write {}: {}; logging to stdout only until it recovers",
                        self.live_path().display(),
                        e
                    );
                    StdoutSink.write_line(&format_record(
                        &format_utc(SystemTime::now()),
                        Level::Warn,
                        module_path!(),
                        &msg,
                        None,
                    ));
                }
            }
        }
    }

    fn flush(&self) {
        if let Some(file) = self.inner.lock().file.as_mut() {
            let _ = file.flush();
            let _ = file.sync_data();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::path::Path;

    fn read_lines(path: &Path) -> Vec<String> {
        fs::read_to_string(path)
            .map(|s| s.lines().map(str::to_string).collect())
            .unwrap_or_default()
    }

    /// Lines from the oldest rotated file to the live file.
    fn retained(dir: &Path, max_files: u32) -> Vec<Vec<String>> {
        let mut files = Vec::new();
        for n in (1..=max_files).rev() {
            let p = dir.join(format!("{}.{}", LOG_FILE_NAME, n));
            if p.exists() {
                files.push(read_lines(&p));
            }
        }
        files.push(read_lines(&dir.join(LOG_FILE_NAME)));
        files
    }

    #[test]
    fn writes_without_rotation_under_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        let sink = FileSink::new(dir.path(), 1024, 3);
        sink.write_line("one");
        sink.write_line("two");
        assert_eq!(read_lines(&dir.path().join(LOG_FILE_NAME)), vec!["one", "two"]);
        assert!(!dir.path().join("blackbox.log.1").exists());
    }

    #[test]
    fn rotates_and_keeps_at_most_max_files() {
        let dir = tempfile::tempdir().unwrap();
        let sink = FileSink::new(dir.path(), 10, 2);
        for line in ["aaaa1", "aaaa2", "aaaa3", "aaaa4", "aaaa5"] {
            sink.write_line(line);
        }
        assert_eq!(read_lines(&dir.path().join(LOG_FILE_NAME)), vec!["aaaa5"]);
        assert_eq!(read_lines(&dir.path().join("blackbox.log.1")), vec!["aaaa4"]);
        assert_eq!(read_lines(&dir.path().join("blackbox.log.2")), vec!["aaaa3"]);
        assert!(!dir.path().join("blackbox.log.3").exists());
    }

    #[test]
    fn survives_an_unwritable_path_and_recovers() {
        let dir = tempfile::tempdir().unwrap();
        let blocker = dir.path().join(LOG_FILE_NAME);
        fs::create_dir(&blocker).unwrap();
        let sink = FileSink::new(dir.path(), 1024, 3);
        sink.write_line("lost while blocked");
        sink.write_line("also lost");
        fs::remove_dir(&blocker).unwrap();
        sink.write_line("after recovery");
        assert_eq!(read_lines(&blocker), vec!["after recovery"]);
    }

    // Feature: black-box-recorder, Property 5: Log file rotation preserves whole, bounded, ordered records
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]
        #[test]
        fn prop_rotation_keeps_whole_bounded_ordered_lines(
            lens in proptest::collection::vec(1usize..80, 0..40),
            max_bytes in 32u64..256,
            max_files in 1u32..4,
        ) {
            let dir = tempfile::tempdir().unwrap();
            let sink = FileSink::new(dir.path(), max_bytes, max_files);
            let written: Vec<String> = lens
                .iter()
                .enumerate()
                .map(|(i, &len)| {
                    let tag = format!("{:04}", i);
                    let pad = len.saturating_sub(tag.len());
                    format!("{}{}", tag, "x".repeat(pad))
                })
                .collect();
            for line in &written {
                sink.write_line(line);
            }

            let files = retained(dir.path(), max_files);
            let rotated_count = (1..=max_files + 1)
                .filter(|n| dir.path().join(format!("{}.{}", LOG_FILE_NAME, n)).exists())
                .count();
            prop_assert!(rotated_count <= max_files as usize);
            for lines in &files {
                let bytes: u64 = lines.iter().map(|l| l.len() as u64 + 1).sum();
                prop_assert!(bytes <= max_bytes || lines.len() == 1);
            }
            let kept: Vec<String> = files.into_iter().flatten().collect();
            prop_assert!(kept.len() <= written.len());
            prop_assert_eq!(&kept[..], &written[written.len() - kept.len()..]);
        }
    }
}