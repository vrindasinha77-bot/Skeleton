use crate::blackbox::context;
use crate::error::{AppError, ErrorCode};
use async_trait::async_trait;
use axum::{extract::FromRequestParts, http::request::Parts};
use hmac::{Hmac, Mac};
use sha2::Sha256;

type HmacSha256 = Hmac<Sha256>;

// The secret key (in production, this would be an environment variable)
const SECRET_KEY: &[u8] = b"super_secret_switch_server_key";

#[derive(Debug, Clone, PartialEq)]
pub enum AppId {
    Ghost,
    Flight,
}

// Pillar 2: The Policy Registry
pub struct AppPolicy {
    pub write_permission: bool,
}

impl AppId {
    pub fn get_policy(&self) -> AppPolicy {
        match self {
            AppId::Ghost => AppPolicy { write_permission: false }, // Ghost is read-only
            AppId::Flight => AppPolicy { write_permission: true },  // Flight can write to the ledger
        }
    }

    fn name(&self) -> &'static str {
        match self {
            AppId::Ghost => "ghost",
            AppId::Flight => "flight",
        }
    }
}

#[async_trait]
impl<S> FromRequestParts<S> for AppId
where
    S: Send + Sync,
{
    type Rejection = AppError;

    /// Rejection details are logged by `AppError`. The submitted signature is
    /// never included in them.
    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        // 1. Get the header. A non-ASCII value counts as missing (401), as before.
        let header_val = parts
            .headers
            .get("X-App-Id")
            .and_then(|v| v.to_str().ok())
            .ok_or_else(|| {
                AppError::new(ErrorCode::IdentityMissing, "X-App-Id missing or not visible ASCII")
            })?;

        // 2. Split into "app_name:signature"
        let mut pieces = header_val.split(':');
        let (app_name, signature) = match (pieces.next(), pieces.next(), pieces.next()) {
            (Some(app), Some(sig), None) => (app, sig),
            _ => {
                return Err(AppError::new(
                    ErrorCode::IdentityMalformed,
                    "X-App-Id is not in app:signature form",
                ))
            }
        };

        // 3. Verify the HMAC signature in constant time.
        let signature = hex::decode(signature)
            .map_err(|_| AppError::new(ErrorCode::IdentityInvalid, "signature is not hex"))?;
        let mut mac = HmacSha256::new_from_slice(SECRET_KEY)
            .map_err(|_| AppError::new(ErrorCode::InternalError, "HMAC key was rejected"))?;
        mac.update(app_name.as_bytes());
        mac.verify_slice(&signature)
            .map_err(|_| AppError::new(ErrorCode::IdentityInvalid, "signature does not match"))?;

        // 4. Determine AppId
        let app_id = match app_name {
            "ghost" => AppId::Ghost,
            "flight" => AppId::Flight,
            _ => {
                return Err(AppError::new(
                    ErrorCode::IdentityMalformed,
                    "signed identity names an unknown app",
                ))
            }
        };

        // The identity is authentic from here on, so logs and envelopes use it.
        context::set_verified_app(app_id.name());

        // 5. Enforce Route Binding (URL must match Identity)
        let path = parts.uri.path();
        if path.starts_with("/ghost") && app_id != AppId::Ghost {
            return Err(AppError::new(ErrorCode::IdentityMismatch, "non-ghost identity on a /ghost route"));
        }
        if path.starts_with("/flight") && app_id != AppId::Flight {
            return Err(AppError::new(ErrorCode::IdentityMismatch, "non-flight identity on a /flight route"));
        }

        Ok(app_id)
    }
}

/// Who may read `/ghost`: a verified identity, or the public demo.
#[derive(Debug, Clone, PartialEq)]
pub enum GhostReader {
    Verified(AppId),
    Demo,
}

impl GhostReader {
    pub fn get_policy(&self) -> AppPolicy {
        match self {
            GhostReader::Verified(app) => app.get_policy(),
            GhostReader::Demo => AppPolicy { write_permission: false },
        }
    }
}

/// Paths the public demo may read: the counsel route and its voice intake.
const DEMO_PATHS: [&str; 2] = ["/ghost", "/ghost/voice"];

/// A request to a `DEMO_PATHS` path (exact) with the exact query pair
/// `demo=true` and no `X-App-Id` header.
pub fn is_demo_request(parts: &Parts) -> bool {
    DEMO_PATHS.contains(&parts.uri.path())
        && !parts.headers.contains_key("X-App-Id")
        && parts.uri.query().is_some_and(|q| q.split('&').any(|pair| pair == "demo=true"))
}

/// The demo skips the Guard only when the server was started in demo mode
/// (`SWITCH_DEMO=1`). A request that carries `X-App-Id` is always verified.
#[async_trait]
impl FromRequestParts<crate::AppState> for GhostReader {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &crate::AppState) -> Result<Self, Self::Rejection> {
        if state.demo_mode && is_demo_request(parts) {
            log::info!("ghost demo request served without X-App-Id");
            return Ok(GhostReader::Demo);
        }
        AppId::from_request_parts(parts, state).await.map(GhostReader::Verified)
    }
}

/// `app:signature` token for `app_name`. `None` only if the HMAC key is rejected.
pub fn generate_signature(app_name: &str) -> Option<String> {
    let mut mac = HmacSha256::new_from_slice(SECRET_KEY).ok()?;
    mac.update(app_name.as_bytes());
    Some(format!("{}:{}", app_name, hex::encode(mac.finalize().into_bytes())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blackbox::context::{self, RequestCtx, RouteApp, REQUEST_CTX};
    use axum::http::Request;

    async fn guard(path: &str, x_app_id: Option<&str>) -> Result<AppId, AppError> {
        let mut req = Request::builder().uri(path);
        if let Some(value) = x_app_id {
            req = req.header("X-App-Id", value);
        }
        let (mut parts, _) = req.body(()).unwrap().into_parts();
        AppId::from_request_parts(&mut parts, &()).await
    }

    fn sig(app: &str) -> String {
        generate_signature(app).unwrap()
    }

    fn code(result: Result<AppId, AppError>) -> ErrorCode {
        result.expect_err("guard should reject").code
    }

    #[test]
    fn generated_tokens_are_deterministic_app_colon_64_hex() {
        let token = sig("ghost");
        assert_eq!(token, sig("ghost"));
        assert_ne!(token, sig("flight"));
        let (app, hex_sig) = token.split_once(':').unwrap();
        assert_eq!(app, "ghost");
        assert_eq!(hex_sig.len(), 64);
        assert!(hex_sig.bytes().all(|b| b.is_ascii_hexdigit()));
    }

    #[test]
    fn policy_registry_ghost_reads_flight_writes() {
        assert!(!AppId::Ghost.get_policy().write_permission);
        assert!(AppId::Flight.get_policy().write_permission);
    }

    #[tokio::test]
    async fn valid_tokens_are_accepted_on_their_own_routes() {
        assert_eq!(guard("/ghost/voice", Some(&sig("ghost"))).await.unwrap(), AppId::Ghost);
        assert_eq!(guard("/flight/book", Some(&sig("flight"))).await.unwrap(), AppId::Flight);
    }

    #[tokio::test]
    async fn routes_outside_both_prefixes_accept_either_identity() {
        assert_eq!(guard("/status", Some(&sig("ghost"))).await.unwrap(), AppId::Ghost);
        assert_eq!(guard("/status", Some(&sig("flight"))).await.unwrap(), AppId::Flight);
    }

    #[tokio::test]
    async fn missing_header_is_identity_missing() {
        let err = guard("/ghost", None).await.unwrap_err();
        assert_eq!((err.code, err.status.as_u16()), (ErrorCode::IdentityMissing, 401));
    }

    #[tokio::test]
    async fn wrong_shape_is_identity_malformed() {
        for value in ["ghost", "ghost:aa:bb", ""] {
            let err = guard("/ghost", Some(value)).await.unwrap_err();
            assert_eq!((err.code, err.status.as_u16()), (ErrorCode::IdentityMalformed, 400), "value {:?}", value);
        }
    }

    #[tokio::test]
    async fn bad_signatures_are_identity_invalid() {
        let flight_hex = sig("flight").split_once(':').unwrap().1.to_string();
        let cases = [
            "ghost:not-hex".to_string(),
            "ghost:00ff".to_string(),
            "ghost:".to_string(),
            format!("ghost:{}", "0".repeat(64)),
            // A real signature, but for a different app name.
            format!("ghost:{}", flight_hex),
        ];
        for value in cases {
            let err = guard("/ghost", Some(&value)).await.unwrap_err();
            assert_eq!((err.code, err.status.as_u16()), (ErrorCode::IdentityInvalid, 401), "value {:?}", value);
        }
    }

    #[tokio::test]
    async fn signed_unknown_app_is_identity_malformed() {
        assert_eq!(code(guard("/status", Some(&sig("admin"))).await), ErrorCode::IdentityMalformed);
    }

    #[tokio::test]
    async fn identity_on_the_other_apps_route_is_mismatch() {
        let err = guard("/ghost/read/1", Some(&sig("flight"))).await.unwrap_err();
        assert_eq!((err.code, err.status.as_u16()), (ErrorCode::IdentityMismatch, 403));
        assert_eq!(code(guard("/flight/book", Some(&sig("ghost"))).await), ErrorCode::IdentityMismatch);
    }

    #[tokio::test]
    async fn rejection_details_never_contain_the_submitted_signature() {
        let forged = format!("ghost:{}", "ab".repeat(32));
        let flight = sig("flight");
        for (path, value) in [("/ghost", forged.as_str()), ("/ghost", flight.as_str())] {
            let err = guard(path, Some(value)).await.unwrap_err();
            let submitted = value.split_once(':').unwrap().1;
            assert!(!err.detail.contains(submitted), "detail leaked signature: {}", err.detail);
        }
    }

    #[tokio::test]
    async fn verified_app_is_recorded_only_for_authentic_identities() {
        let ctx = RequestCtx::new("t-guard-ctx".into(), RouteApp::Ghost);
        REQUEST_CTX
            .scope(ctx, async {
                guard("/ghost", Some("ghost:00ff")).await.unwrap_err();
                assert_eq!(context::current().unwrap().verified_app, None);
                guard("/ghost", Some(&sig("ghost"))).await.unwrap();
                assert_eq!(context::current().unwrap().verified_app, Some("ghost"));
            })
            .await;

        // A mismatch still comes from an authentic token, so the app is recorded.
        let ctx = RequestCtx::new("t-guard-ctx-2".into(), RouteApp::Ghost);
        REQUEST_CTX
            .scope(ctx, async {
                guard("/ghost", Some(&sig("flight"))).await.unwrap_err();
                assert_eq!(context::current().unwrap().verified_app, Some("flight"));
            })
            .await;
    }
}