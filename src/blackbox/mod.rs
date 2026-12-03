//! Pillar 6: The Black Box Recorder.
//!
//! One log pipeline (the `log` facade with custom sinks), request IDs,
//! per-app JSON error envelopes, and panic containment.

pub mod context;
pub mod file_sink;
pub mod logger;
pub mod middleware;
pub mod panic_hook;
pub mod sanitize;
pub mod sink;
#[cfg(test)]
pub mod test_support;

use log::LevelFilter;
use std::path::PathBuf;
use std::sync::Arc;

pub use middleware::with_blackbox;

/// Environment variable holding the minimum log level.
pub const LEVEL_ENV_VAR: &str = "SWITCH_LOG";
/// `blackbox.log` rotates before it would grow past this size (10 MiB).
pub const DEFAULT_MAX_BYTES: u64 = 10 * 1024 * 1024;
/// Rotated files kept: `blackbox.log.1` to `blackbox.log.3`.
pub const DEFAULT_MAX_FILES: u32 = 3;

pub struct LoggerConfig {
    pub data_dir: PathBuf,
    pub level: LevelFilter,
    pub max_bytes: u64,
    pub max_files: u32,
    /// The raw `SWITCH_LOG` value, kept only when it could not be parsed.
    pub invalid_level: Option<String>,
}

impl LoggerConfig {
    /// Defaults (10 MiB, 3 files) with the level taken from `SWITCH_LOG`.
    pub fn from_env(data_dir: impl Into<PathBuf>) -> Self {
        let raw = std::env::var(LEVEL_ENV_VAR).ok();
        let (level, invalid) = parse_level(raw.as_deref());
        Self {
            data_dir: data_dir.into(),
            level,
            max_bytes: DEFAULT_MAX_BYTES,
            max_files: DEFAULT_MAX_FILES,
            invalid_level: if invalid { raw } else { None },
        }
    }
}

/// Unset or empty means `info`. Anything unrecognised also means `info`,
/// with the second value `true` so the caller can warn about it.
pub fn parse_level(value: Option<&str>) -> (LevelFilter, bool) {
    match value.map(str::trim) {
        None | Some("") => (LevelFilter::Info, false),
        Some(v) => match v.parse::<LevelFilter>() {
            Ok(level) => (level, false),
            Err(_) => (LevelFilter::Info, true),
        },
    }
}

/// Installs the global logger (stdout + `blackbox.log` in the data dir).
/// Returns `false` if a logger was already installed.
pub fn init(config: LoggerConfig) -> bool {
    let sinks: Vec<Arc<dyn sink::LogSink>> = vec![
        Arc::new(sink::StdoutSink),
        Arc::new(file_sink::FileSink::new(
            config.data_dir.clone(),
            config.max_bytes,
            config.max_files,
        )),
    ];
    let logger = logger::BlackBoxLogger::new(sinks, config.level);
    if log::set_boxed_logger(Box::new(logger)).is_err() {
        return false;
    }
    log::set_max_level(config.level);
    if let Some(raw) = &config.invalid_level {
        log::warn!(
            "{}={} is not a log level; using info",
            LEVEL_ENV_VAR,
            sanitize::client_value(raw)
        );
    }
    log::info!(
        "black box recorder started: level={} file={}",
        config.level,
        config.data_dir.join(file_sink::LOG_FILE_NAME).display()
    );
    true
}

/// Flushes every sink. Call before `std::process::exit`.
pub fn flush() {
    log::logger().flush();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn level_parsing() {
        assert_eq!(parse_level(None), (LevelFilter::Info, false));
        assert_eq!(parse_level(Some("")), (LevelFilter::Info, false));
        assert_eq!(parse_level(Some("debug")), (LevelFilter::Debug, false));
        assert_eq!(parse_level(Some("WARN")), (LevelFilter::Warn, false));
        assert_eq!(parse_level(Some("loud")), (LevelFilter::Info, true));
    }
}