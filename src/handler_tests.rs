//! Endpoint behaviour for Flight bookings and Ghost voice, through the real router.

use crate::test_helpers::{send, send_to, test_state, token, Req};
use crate::voice::MockVoiceEngine;
use axum::http::StatusCode;
use serde_json::Value;
use std::sync::Arc;

fn booking(body: &str) -> axum::http::Request<axum::body::Body> {
    Req::new("POST", "/flight/book").app(&token("flight")).json().body(body.to_string())
}

fn voice(app: Option<&str>, audio: Vec<u8>) -> axum::http::Request<axum::body::Body> {
    let req = Req::new("POST", "/ghost/voice");
    match app {
        Some(app) => req.app(app).body(audio),
        None => req.body(audio),
    }
}

#[tokio::test]
async fn flight_book_logs_transaction_in_flight_brain() {
    let dir = tempfile::tempdir().unwrap();
    let state = test_state(dir.path());
    let res = send_to(&state, booking(r#"{"passenger_name":"Asha","seat":"14A","amount":199.5}"#)).await;

    assert_eq!(res.status, StatusCode::OK, "body: {}", res.body);
    let json = res.json();
    let record_id = json["record_id"].as_u64().unwrap();
    assert!(json["raw_file_data"].as_str().unwrap().contains("Asha -> Seat 14A"));

    assert_eq!(state.flight_brain.len(), 1);
    let tx = state.flight_brain.pop_front().unwrap();
    assert_eq!(tx.tx_id, record_id);
    assert_eq!(tx.amount, 199.5);
    assert_eq!(tx.payload, "Asha -> Seat 14A");
    assert!(tx.timestamp > 0);
}

#[tokio::test]
async fn flight_book_amount_defaults_to_zero_when_omitted() {
    let dir = tempfile::tempdir().unwrap();
    let state = test_state(dir.path());
    let res = send_to(&state, booking(r#"{"passenger_name":"Ravi","seat":"2C"}"#)).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(state.flight_brain.pop_front().unwrap().amount, 0.0);
}

#[tokio::test]
async fn flight_book_keeps_bookings_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let state = test_state(dir.path());
    for seat in ["1A", "1B", "1C"] {
        let body = format!(r#"{{"passenger_name":"P","seat":"{}"}}"#, seat);
        assert_eq!(send_to(&state, booking(&body)).await.status, StatusCode::OK);
    }
    let seats: Vec<String> = std::iter::from_fn(|| state.flight_brain.pop_front()).map(|tx| tx.payload).collect();
    assert_eq!(seats, vec!["P -> Seat 1A", "P -> Seat 1B", "P -> Seat 1C"]);
}

#[tokio::test]
async fn flight_book_rejects_ghost_identity_without_logging() {
    let dir = tempfile::tempdir().unwrap();
    let state = test_state(dir.path());
    let req = Req::new("POST", "/flight/book").app(&token("ghost")).json().body(r#"{"passenger_name":"Asha","seat":"14A"}"#);
    let res = send_to(&state, req).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    assert!(state.flight_brain.is_empty());
}

#[tokio::test]
async fn flight_book_malformed_body_is_client_error_and_logs_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let state = test_state(dir.path());
    for body in ["not json", r#"{"passenger_name":"Asha"}"#, ""] {
        let res = send_to(&state, booking(body)).await;
        assert!(res.status.is_client_error(), "body {:?} gave {}", body, res.status);
        assert_eq!(res.json()["error"]["code"], "BODY_INVALID");
    }
    assert!(state.flight_brain.is_empty());
}

#[tokio::test]
async fn ghost_voice_returns_matching_verse() {
    let dir = tempfile::tempdir().unwrap();
    let state = test_state(dir.path());
    let res = send_to(&state, voice(Some(&token("ghost")), b"tell me about my prescribed duty".to_vec())).await;

    assert_eq!(res.status, StatusCode::OK, "body: {}", res.body);
    let json: Value = res.json();
    assert_eq!(json["app"], "ghost");
    assert_eq!(json["write_access"], false);
    assert_eq!(json["transcript"], "tell me about my prescribed duty");
    assert_eq!(json["verse_id"], "BG2.47");
    assert!(!json["healing_message"].as_str().unwrap().is_empty());
}

#[tokio::test]
async fn ghost_voice_without_identity_is_unauthorized() {
    let dir = tempfile::tempdir().unwrap();
    let res = send_to(&test_state(dir.path()), voice(None, b"prescribed duty".to_vec())).await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn ghost_voice_with_forged_signature_is_unauthorized() {
    let dir = tempfile::tempdir().unwrap();
    let forged = "ghost:0000000000000000000000000000000000000000000000000000000000000000";
    let res = send_to(&test_state(dir.path()), voice(Some(forged), b"prescribed duty".to_vec())).await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn ghost_voice_rejects_flight_identity() {
    let dir = tempfile::tempdir().unwrap();
    let res = send_to(&test_state(dir.path()), voice(Some(&token("flight")), b"prescribed duty".to_vec())).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn ghost_voice_empty_upload_is_bad_request() {
    let dir = tempfile::tempdir().unwrap();
    let res = send_to(&test_state(dir.path()), voice(Some(&token("ghost")), Vec::new())).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn ghost_voice_undecodable_audio_is_unsupported_media_type() {
    let dir = tempfile::tempdir().unwrap();
    let res = send_to(&test_state(dir.path()), voice(Some(&token("ghost")), vec![0xFF, 0xFE, 0xFD])).await;
    assert_eq!(res.status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
}

#[tokio::test]
async fn ghost_voice_blank_transcript_is_unprocessable() {
    let dir = tempfile::tempdir().unwrap();
    let res = send_to(&test_state(dir.path()), voice(Some(&token("ghost")), b"   ".to_vec())).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn ghost_voice_no_matching_verse_is_not_found() {
    let dir = tempfile::tempdir().unwrap();
    let res = send_to(&test_state(dir.path()), voice(Some(&token("ghost")), b"zzzzqqqq".to_vec())).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn ghost_voice_oversized_upload_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let too_big = vec![b'a'; crate::MAX_AUDIO_BYTES + 1];
    let res = send_to(&test_state(dir.path()), voice(Some(&token("ghost")), too_big)).await;
    assert_eq!(res.status, StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn ghost_voice_uses_swapped_engine() {
    // A fixed-transcript engine overrides whatever bytes were uploaded, which
    // shows the handler goes through the trait object.
    let dir = tempfile::tempdir().unwrap();
    let mut state = crate::test_helpers::test_state(dir.path());
    state.voice = Arc::new(MockVoiceEngine::with_transcript("prescribed duty"));
    let res = send(crate::build_router(state), voice(Some(&token("ghost")), vec![0xFF, 0x00, 0x01])).await;
    assert_eq!(res.status, StatusCode::OK, "body: {}", res.body);
    assert_eq!(res.json()["verse_id"], "BG2.47");
}