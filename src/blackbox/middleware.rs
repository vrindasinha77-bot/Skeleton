//! The request layer: request IDs, panic containment, JSON envelopes for
//! framework rejections, and one access record per request.

use super::context::{self, RequestCtx, REQUEST_CTX};
use super::sanitize::client_value;
use crate::error::{render_envelope, ErrorCode, ErrorMarker};
use axum::extract::Request;
use axum::http::{header, HeaderName, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::Response;
use axum::Router;
use futures_util::FutureExt;
use std::panic::AssertUnwindSafe;
use std::time::Instant;

pub static REQUEST_ID_HEADER: HeaderName = HeaderName::from_static("x-request-id");

/// Wraps every route (and the fallback) of `router` in the Black Box layer.
/// Tests add extra routes to `router` before calling this.
pub fn with_blackbox(router: Router) -> Router {
    router.layer(axum::middleware::from_fn(blackbox_layer))
}

pub async fn blackbox_layer(req: Request, next: Next) -> Response {
    let started = Instant::now();
    let incoming_id = req.headers().get(&REQUEST_ID_HEADER).and_then(|v| v.to_str().ok());
    let id = context::resolve_request_id(incoming_id);
    let method = req.method().clone();
    let path = client_value(req.uri().path());
    let ctx = RequestCtx::new(id, context::route_app_for(req.uri().path()));

    let outcome = REQUEST_CTX
        .scope(ctx.clone(), AssertUnwindSafe(next.run(req)).catch_unwind())
        .await;
    let snapshot = ctx.snapshot();

    // The panic hook has already logged the panic with this request's ID.
    let mut response = outcome.unwrap_or_else(|_| {
        render_envelope(
            ErrorCode::InternalError,
            StatusCode::INTERNAL_SERVER_ERROR,
            snapshot.envelope_app(),
            &snapshot.id,
        )
    });

    // Axum's own rejections (unknown route, wrong method, bad JSON, body too
    // large) arrive as plain text without our marker. Their text can quote
    // the request body, so it is discarded and never logged.
    let status = response.status();
    if is_error(status) && response.extensions().get::<ErrorMarker>().is_none() {
        let allow = response.headers().get(header::ALLOW).cloned();
        response = render_envelope(code_for_status(status), status, snapshot.envelope_app(), &snapshot.id);
        if let Some(allow) = allow {
            response.headers_mut().insert(header::ALLOW, allow);
        }
    }

    if let Ok(value) = HeaderValue::from_str(&snapshot.id) {
        response.headers_mut().insert(REQUEST_ID_HEADER.clone(), value);
    }

    let code = response.extensions().get::<ErrorMarker>().map(|m| m.code);
    let latency_ms = started.elapsed().as_millis();
    REQUEST_CTX.sync_scope(ctx, || write_access_record(&method, &path, status, latency_ms, code));
    response
}

fn is_error(status: StatusCode) -> bool {
    status.is_client_error() || status.is_server_error()
}

fn code_for_status(status: StatusCode) -> ErrorCode {
    match status.as_u16() {
        404 => ErrorCode::RouteNotFound,
        405 => ErrorCode::MethodNotAllowed,
        413 => ErrorCode::BodyTooLarge,
        415 => ErrorCode::MediaTypeUnsupported,
        s if s >= 500 => ErrorCode::InternalError,
        _ => ErrorCode::BodyInvalid,
    }
}

fn write_access_record(
    method: &Method,
    path: &str,
    status: StatusCode,
    latency_ms: u128,
    code: Option<ErrorCode>,
) {
    let code = code.map(|c| format!(" code={}", c.as_str())).unwrap_or_default();
    let msg = format!(
        "access method={} path={} status={}{} latency_ms={}",
        method,
        path,
        status.as_u16(),
        code,
        latency_ms
    );
    if status.is_server_error() {
        log::error!("{}", msg);
    } else if status.is_client_error() {
        log::warn!("{}", msg);
    } else {
        log::info!("{}", msg);
    }
}