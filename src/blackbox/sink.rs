//! Log destinations.

use std::io::Write;

/// A destination for formatted log records. Implementations must never panic.
pub trait LogSink: Send + Sync {
    /// Writes one already-formatted, single-line record.
    fn write_line(&self, line: &str);
    fn flush(&self);
}

/// Writes records to stdout. Errors (for example a closed stdout) are ignored.
pub struct StdoutSink;

impl LogSink for StdoutSink {
    fn write_line(&self, line: &str) {
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{}", line);
    }

    fn flush(&self) {
        let _ = std::io::stdout().lock().flush();
    }
}

/// Keeps records in memory so tests can inspect them.
#[cfg(test)]
pub struct MemorySink {
    lines: parking_lot::Mutex<Vec<String>>,
}

#[cfg(test)]
impl MemorySink {
    pub fn new() -> std::sync::Arc<Self> {
        std::sync::Arc::new(Self { lines: parking_lot::Mutex::new(Vec::new()) })
    }

    pub fn records(&self) -> Vec<String> {
        self.lines.lock().clone()
    }
}

#[cfg(test)]
impl LogSink for MemorySink {
    fn write_line(&self, line: &str) {
        self.lines.lock().push(line.to_string());
    }

    fn flush(&self) {}
}