//! The `log::Log` implementation and the one-line record format.

use super::context::{self, CtxSnapshot};
use super::sanitize::escape_control;
use super::sink::LogSink;
use log::{Level, LevelFilter, Metadata, Record};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

/// Formats each `log` record once and hands it to every sink.
pub struct BlackBoxLogger {
    sinks: Vec<Arc<dyn LogSink>>,
    level: LevelFilter,
}

impl BlackBoxLogger {
    pub fn new(sinks: Vec<Arc<dyn LogSink>>, level: LevelFilter) -> Self {
        Self { sinks, level }
    }
}

impl log::Log for BlackBoxLogger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        metadata.level() <= self.level
    }

    fn log(&self, record: &Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let ctx = context::current();
        let line = format_record(
            &format_utc(SystemTime::now()),
            record.level(),
            record.target(),
            &record.args().to_string(),
            ctx.as_ref(),
        );
        for sink in &self.sinks {
            sink.write_line(&line);
        }
    }

    fn flush(&self) {
        for sink in &self.sinks {
            sink.flush();
        }
    }
}

/// `{ts} {LEVEL} {target}[ req={id} app={app}] {message}` on one line.
/// The message is escaped, so a record can never contain a line break.
pub fn format_record(
    ts: &str,
    level: Level,
    target: &str,
    msg: &str,
    ctx: Option<&CtxSnapshot>,
) -> String {
    let mut line = format!("{} {:<5} {}", ts, level, escape_control(target));
    if let Some(ctx) = ctx {
        line.push_str(" req=");
        line.push_str(&escape_control(&ctx.id));
        line.push_str(" app=");
        line.push_str(ctx.log_app());
    }
    line.push(' ');
    line.push_str(&escape_control(msg));
    line
}

/// `YYYY-MM-DDTHH:MM:SS.mmmZ` in UTC. Times before 1970 clamp to the epoch.
pub fn format_utc(t: SystemTime) -> String {
    let since_epoch = t.duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs = since_epoch.as_secs();
    let (year, month, day) = civil_from_days((secs / 86_400) as i64);
    let rem = secs % 86_400;
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        year,
        month,
        day,
        rem / 3_600,
        (rem % 3_600) / 60,
        rem % 60,
        since_epoch.subsec_millis()
    )
}

/// Howard Hinnant's days-to-civil-date algorithm (proleptic Gregorian).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = (if z >= 0 { z } else { z - 146_096 }) / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + if month <= 2 { 1 } else { 0 };
    (year, month as u32, day as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blackbox::context::RouteApp;
    use proptest::prelude::*;
    use std::time::Duration;

    fn at(secs: u64, millis: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(secs) + Duration::from_millis(millis)
    }

    #[test]
    fn utc_known_vectors() {
        assert_eq!(format_utc(UNIX_EPOCH), "1970-01-01T00:00:00.000Z");
        assert_eq!(format_utc(at(1_709_208_000, 0)), "2024-02-29T12:00:00.000Z");
        assert_eq!(format_utc(at(1_795_891_515, 123)), "2026-11-28T18:45:15.123Z");
    }

    #[test]
    fn record_layout_inside_and_outside_a_request() {
        let ctx = CtxSnapshot { id: "r-1".into(), route_app: RouteApp::Flight, verified_app: Some("flight") };
        assert_eq!(
            format_record("T", Level::Warn, "switch_server::x", "hello", Some(&ctx)),
            "T WARN  switch_server::x req=r-1 app=flight hello"
        );
        assert_eq!(
            format_record("T", Level::Info, "switch_server::x", "hi", None),
            "T INFO  switch_server::x hi"
        );
    }

    // Feature: black-box-recorder, Property 2: Formatted log lines are single-line
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]
        #[test]
        fn prop_record_is_single_line(
            msg in proptest::collection::vec(any::<char>(), 0..200),
            target in proptest::collection::vec(any::<char>(), 0..40),
            id in proptest::collection::vec(any::<char>(), 0..40),
            with_ctx in any::<bool>(),
            level_idx in 0usize..5,
        ) {
            let levels = [Level::Error, Level::Warn, Level::Info, Level::Debug, Level::Trace];
            let msg: String = msg.into_iter().collect();
            let target: String = target.into_iter().collect();
            let ctx = CtxSnapshot { id: id.into_iter().collect(), route_app: RouteApp::Ghost, verified_app: None };
            let line = format_record("T", levels[level_idx], &target, &msg, with_ctx.then_some(&ctx));
            prop_assert!(!line.contains('\n') && !line.contains('\r'));
        }
    }

    // Feature: black-box-recorder, Property 9: UTC timestamp formatting matches known vectors and is monotonic
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]
        #[test]
        fn prop_utc_is_monotonic(a in 0u64..253_402_300_800, b in 0u64..253_402_300_800, ma in 0u64..1000, mb in 0u64..1000) {
            let (x, y) = (at(a, ma), at(b, mb));
            let (lo, hi) = if x <= y { (x, y) } else { (y, x) };
            prop_assert!(format_utc(lo) <= format_utc(hi));
        }
    }
}