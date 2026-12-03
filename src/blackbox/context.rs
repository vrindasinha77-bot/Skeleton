//! Per-request context (request ID and app) kept in a task-local, so every
//! log record emitted while a request is handled carries both, with no
//! changes at the call sites.

use parking_lot::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

/// Longest `X-Request-Id` value accepted from a client.
pub const MAX_REQUEST_ID_LEN: usize = 64;

/// The app a route belongs to, judged from its path prefix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RouteApp {
    Ghost,
    Flight,
    Unknown,
}

impl RouteApp {
    #[cfg(test)]
    pub fn as_str(self) -> &'static str {
        match self {
            RouteApp::Ghost => "ghost",
            RouteApp::Flight => "flight",
            RouteApp::Unknown => "unknown",
        }
    }

    fn from_verified(app: &str) -> Self {
        match app {
            "ghost" => RouteApp::Ghost,
            "flight" => RouteApp::Flight,
            _ => RouteApp::Unknown,
        }
    }
}

/// Same prefix rule as the Guard's route binding in `app_id.rs`.
pub fn route_app_for(path: &str) -> RouteApp {
    if path.starts_with("/ghost") {
        RouteApp::Ghost
    } else if path.starts_with("/flight") {
        RouteApp::Flight
    } else {
        RouteApp::Unknown
    }
}

/// Live context for one request.
pub struct RequestCtx {
    id: String,
    route_app: RouteApp,
    verified_app: Mutex<Option<&'static str>>,
}

impl RequestCtx {
    pub fn new(id: String, route_app: RouteApp) -> Arc<Self> {
        Arc::new(Self { id, route_app, verified_app: Mutex::new(None) })
    }

    pub fn snapshot(&self) -> CtxSnapshot {
        CtxSnapshot {
            id: self.id.clone(),
            route_app: self.route_app,
            verified_app: *self.verified_app.lock(),
        }
    }
}

/// A copy of the request context at one moment.
#[derive(Clone, Debug)]
pub struct CtxSnapshot {
    pub id: String,
    pub route_app: RouteApp,
    pub verified_app: Option<&'static str>,
}

impl CtxSnapshot {
    /// App name for log records: the verified identity, never a header value.
    pub fn log_app(&self) -> &'static str {
        self.verified_app.unwrap_or("unauthenticated")
    }

    /// App whose envelope an error uses: verified identity, else route prefix.
    pub fn envelope_app(&self) -> RouteApp {
        self.verified_app.map(RouteApp::from_verified).unwrap_or(self.route_app)
    }
}

tokio::task_local! {
    pub static REQUEST_CTX: Arc<RequestCtx>;
}

/// The current request's context, or `None` outside request handling.
pub fn current() -> Option<CtxSnapshot> {
    REQUEST_CTX.try_with(|ctx| ctx.snapshot()).ok()
}

/// Records the identity the Guard verified. No-op outside a request.
pub fn set_verified_app(app: &'static str) {
    let _ = REQUEST_CTX.try_with(|ctx| *ctx.verified_app.lock() = Some(app));
}

/// 1 to 64 characters from `A-Z a-z 0-9 - _`.
pub fn is_valid_request_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= MAX_REQUEST_ID_LEN
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Reuses a valid client `X-Request-Id`, otherwise generates one.
pub fn resolve_request_id(header: Option<&str>) -> String {
    match header {
        Some(id) if is_valid_request_id(id) => id.to_string(),
        _ => generate_request_id(),
    }
}

static REQUEST_COUNTER: AtomicU64 = AtomicU64::new(1);
static PROCESS_PREFIX: OnceLock<u32> = OnceLock::new();

/// `{process prefix}-{counter}`; never repeats within one process run.
pub fn generate_request_id() -> String {
    let prefix = *PROCESS_PREFIX.get_or_init(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u32)
            .unwrap_or(0)
    });
    let n = REQUEST_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{:08x}-{:x}", prefix, n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::collections::HashSet;

    fn reference_valid(s: &str) -> bool {
        let n = s.chars().count();
        (1..=64).contains(&n)
            && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    }

    #[test]
    fn request_id_examples() {
        assert!(!is_valid_request_id(""));
        assert!(!is_valid_request_id(&"a".repeat(65)));
        assert!(is_valid_request_id(&"a".repeat(64)));
        assert!(!is_valid_request_id("has space"));
        assert!(!is_valid_request_id("new\nline"));
        assert_eq!(resolve_request_id(Some("client-id_1")), "client-id_1");
        assert_ne!(resolve_request_id(Some("bad id")), "bad id");
    }

    #[test]
    fn route_app_follows_guard_prefixes() {
        assert_eq!(route_app_for("/ghost/voice"), RouteApp::Ghost);
        assert_eq!(route_app_for("/flight/book"), RouteApp::Flight);
        assert_eq!(route_app_for("/"), RouteApp::Unknown);
    }

    #[test]
    fn generated_ids_are_valid_and_unique() {
        let ids: Vec<String> = (0..10_000).map(|_| generate_request_id()).collect();
        assert!(ids.iter().all(|id| is_valid_request_id(id)));
        let unique: HashSet<&String> = ids.iter().collect();
        assert_eq!(unique.len(), ids.len());
    }

    #[tokio::test]
    async fn context_is_visible_only_inside_scope() {
        assert!(current().is_none());
        let ctx = RequestCtx::new("abc".into(), RouteApp::Ghost);
        REQUEST_CTX
            .scope(ctx, async {
                let snap = current().unwrap();
                assert_eq!(snap.id, "abc");
                assert_eq!(snap.log_app(), "unauthenticated");
                assert_eq!(snap.envelope_app(), RouteApp::Ghost);
                set_verified_app("flight");
                let snap = current().unwrap();
                assert_eq!(snap.log_app(), "flight");
                assert_eq!(snap.envelope_app(), RouteApp::Flight);
            })
            .await;
        assert!(current().is_none());
    }

    // Feature: black-box-recorder, Property 3: Request ID validity and uniqueness
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]
        #[test]
        fn prop_validator_matches_reference(chars in proptest::collection::vec(any::<char>(), 0..80)) {
            let s: String = chars.into_iter().collect();
            prop_assert_eq!(is_valid_request_id(&s), reference_valid(&s));
        }

        #[test]
        fn prop_validator_accepts_charset_strings(s in "[A-Za-z0-9_-]{1,64}") {
            prop_assert!(is_valid_request_id(&s));
            prop_assert_eq!(resolve_request_id(Some(&s)), s);
        }
    }
}