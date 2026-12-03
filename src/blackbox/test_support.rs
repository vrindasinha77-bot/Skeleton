//! Log capture for tests. `log` allows one global logger per process, so
//! every test shares this sink and filters on its own request IDs or text.

use super::logger::BlackBoxLogger;
use super::sink::{LogSink, MemorySink};
use log::LevelFilter;
use std::sync::{Arc, Once, OnceLock};

static CAPTURE: OnceLock<Arc<MemorySink>> = OnceLock::new();
static PANIC_HOOK: Once = Once::new();

/// Installs the capturing logger on first use and returns its sink.
pub fn capture() -> Arc<MemorySink> {
    CAPTURE
        .get_or_init(|| {
            let sink = MemorySink::new();
            let sinks: Vec<Arc<dyn LogSink>> = vec![sink.clone()];
            let logger = BlackBoxLogger::new(sinks, LevelFilter::Debug);
            if log::set_boxed_logger(Box::new(logger)).is_ok() {
                log::set_max_level(LevelFilter::Debug);
            }
            sink
        })
        .clone()
}

/// Records tagged with `req=<request_id>`.
pub fn records_for(request_id: &str) -> Vec<String> {
    let needle = format!(" req={} ", request_id);
    capture().records().into_iter().filter(|line| line.contains(&needle)).collect()
}

pub fn install_panic_hook_once() {
    PANIC_HOOK.call_once(super::panic_hook::install);
}