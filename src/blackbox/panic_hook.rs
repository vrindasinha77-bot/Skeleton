//! Logs every panic (inside or outside request handling) through the logger.

/// Installs a panic hook that logs message, location, thread, and (through the
/// logger's request context) the request ID, then runs the previous hook.
/// Panic text is never put in a client response.
pub fn install() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let payload = info.payload();
        let message = if let Some(s) = payload.downcast_ref::<&str>() {
            (*s).to_string()
        } else if let Some(s) = payload.downcast_ref::<String>() {
            s.clone()
        } else {
            "<non-string payload>".to_string()
        };
        let location = info
            .location()
            .map(|l| format!("{}:{}", l.file(), l.line()))
            .unwrap_or_else(|| "<unknown>".to_string());
        let thread = std::thread::current();
        log::error!(
            "panic at {} on thread '{}': {}",
            location,
            thread.name().unwrap_or("<unnamed>"),
            message
        );
        log::logger().flush();
        previous(info);
    }));
}