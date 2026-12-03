//! Flight routes beyond booking: the ledger view and the demo identity tokens.

use crate::app_id::{generate_signature, AppId};
use crate::error::{AppError, ErrorCode};
use crate::AppState;
use axum::{
    extract::State,
    http::{header, StatusCode},
    response::IntoResponse,
    Json,
};
use serde_json::{json, Value};

/// How many of the newest transactions the ledger view lists.
pub const LEDGER_LIMIT: usize = 25;

/// `GET /flight/ledger`: the Flight Brain's newest transactions (a doubly
/// linked list), each with the raw record read back from `master.dat`, plus
/// the Range Map's size. Only the Flight identity may read it; the Guard's
/// route binding turns a Ghost identity away with 403.
pub async fn flight_ledger_handler(
    app_id: AppId,
    State(state): State<AppState>,
) -> Result<Json<Value>, AppError> {
    let policy = app_id.get_policy();
    let records: Vec<Value> = state
        .flight_brain
        .recent(LEDGER_LIMIT)
        .into_iter()
        .map(|tx| {
            json!({
                "tx_id": tx.tx_id,
                "amount": tx.amount,
                "timestamp": tx.timestamp,
                "payload": tx.payload,
                // null only if the read-back fails; the write is durable either way.
                "raw_file_data": state.cmd_storage.read(tx.tx_id),
            })
        })
        .collect();
    // One pass over the Range Map: it holds every committed record.
    let entries = state.query_storage.range_entries();
    let last_record_id = entries.iter().map(|(seq, _)| *seq).max();
    Ok(Json(json!({
        "app": "flight",
        "write_access": policy.write_permission,
        "brain": {
            "structure": "doubly linked list",
            "length": state.flight_brain.len(),
            "shown": records.len(),
            "records": records,
        },
        "storage": {
            "range_map_entries": entries.len(),
            "last_record_id": last_record_id,
        },
    })))
}

/// `GET /flight/demo-tokens`: the same `app:signature` identity tokens the
/// server prints at startup, so the browser demo can send real signed
/// `X-App-Id` headers. It exists only in demo mode (`SWITCH_DEMO=1`); otherwise
/// the route does not exist (404). The server listens on localhost only.
pub async fn flight_demo_tokens_handler(State(state): State<AppState>) -> Result<impl IntoResponse, AppError> {
    if !state.demo_mode {
        return Err(AppError::new(ErrorCode::RouteNotFound, "demo tokens requested while demo mode is off"));
    }
    let token = |app: &str| {
        generate_signature(app).ok_or_else(|| AppError::new(ErrorCode::InternalError, "HMAC key was rejected"))
    };
    let body = json!({
        "demo": true,
        "tokens": { "flight": token("flight")?, "ghost": token("ghost")? },
    });
    log::info!("flight demo: identity tokens issued to the browser (SWITCH_DEMO is on)");
    Ok((StatusCode::OK, [(header::CACHE_CONTROL, "no-store")], Json(body)))
}
