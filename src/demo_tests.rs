//! `/ghost?demo=true` skips the Guard only in demo mode, only on `/ghost`,
//! and only when no `X-App-Id` header is sent.

use crate::test_helpers::{send_to, test_state, token, Req};
use crate::AppState;
use axum::http::StatusCode;
use std::path::Path;

fn demo_state(dir: &Path) -> AppState {
    let mut state = test_state(dir);
    state.demo_mode = true;
    state
}

#[tokio::test]
async fn demo_query_is_rejected_when_demo_mode_is_off() {
    let dir = tempfile::tempdir().unwrap();
    let state = test_state(dir.path());
    let res = send_to(&state, Req::new("GET", "/ghost?demo=true&query=prescribed%20duty").empty()).await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED, "body: {}", res.body);
}

#[tokio::test]
async fn demo_get_finds_verse_without_token() {
    let dir = tempfile::tempdir().unwrap();
    let state = demo_state(dir.path());
    let res = send_to(&state, Req::new("GET", "/ghost?demo=true&query=prescribed%20duty").empty()).await;
    assert_eq!(res.status, StatusCode::OK, "body: {}", res.body);
    let json = res.json();
    assert_eq!(json["verse_id"], "BG2.47");
    assert_eq!(json["chapter"], 2);
    assert_eq!(json["verse"], 47);
    assert_eq!(json["write_access"], false);
    assert!(json["healing_message"].as_str().unwrap().contains("prescribed duty"));
}

#[tokio::test]
async fn demo_post_json_finds_verse_read_only() {
    let dir = tempfile::tempdir().unwrap();
    let state = demo_state(dir.path());
    let req = Req::new("POST", "/ghost?demo=true").json().body(r#"{"query":"prescribed duty"}"#);
    let res = send_to(&state, req).await;
    assert_eq!(res.status, StatusCode::OK, "body: {}", res.body);
    assert_eq!(res.json()["verse_id"], "BG2.47");
    assert_eq!(res.json()["write_access"], false);
}

#[tokio::test]
async fn demo_no_match_returns_ghost_404_envelope() {
    let dir = tempfile::tempdir().unwrap();
    let state = demo_state(dir.path());
    let req = Req::new("POST", "/ghost?demo=true").json().body(r#"{"query":"zzzz qqqq"}"#);
    let res = send_to(&state, req).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND, "body: {}", res.body);
    let json = res.json();
    assert_eq!(json["app"], "ghost");
    assert_eq!(json["error"]["code"], "VERSE_NOT_FOUND");
}

#[tokio::test]
async fn demo_flag_must_be_exact_and_route_must_be_ghost() {
    let dir = tempfile::tempdir().unwrap();
    let state = demo_state(dir.path());
    for (method, uri) in [
        ("GET", "/ghost?demo=false&query=duty"),
        ("GET", "/ghost?demo=TRUE&query=duty"),
        ("GET", "/ghost?demo=true1&query=duty"),
        ("GET", "/ghost?query=duty"),
        ("GET", "/ghost/read/1?demo=true"),
        ("GET", "/flight?demo=true"),
        ("POST", "/flight/book?demo=true"),
        ("POST", "/ghost/voice?demo=1"),
        ("POST", "/ghost/voice?demo=TRUE"),
    ] {
        let res = send_to(&state, Req::new(method, uri).empty()).await;
        assert_eq!(res.status, StatusCode::UNAUTHORIZED, "{} {} -> {}", method, uri, res.body);
    }
}

#[tokio::test]
async fn demo_voice_transcribes_and_counsels_without_token() {
    let dir = tempfile::tempdir().unwrap();
    let state = demo_state(dir.path());
    // The mock engine treats the uploaded bytes as the transcript.
    let res = send_to(&state, Req::new("POST", "/ghost/voice?demo=true").body("my work deadline")).await;
    assert_eq!(res.status, StatusCode::OK, "body: {}", res.body);
    let json = res.json();
    assert_eq!(json["transcript"], "my work deadline");
    assert_eq!(json["theme"], "work");
    assert_eq!(json["verse_id"], "BG2.47");
    assert_eq!(json["write_access"], false);
}

#[tokio::test]
async fn demo_voice_is_rejected_when_demo_mode_is_off() {
    let dir = tempfile::tempdir().unwrap();
    let state = test_state(dir.path());
    let res = send_to(&state, Req::new("POST", "/ghost/voice?demo=true").body("my work")).await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED, "body: {}", res.body);
}

#[tokio::test]
async fn demo_counsel_has_empathy_verse_meaning_and_application() {
    let dir = tempfile::tempdir().unwrap();
    let state = demo_state(dir.path());
    let req = Req::new("POST", "/ghost?demo=true").json().body(r#"{"query":"I am scared I will fail my exam"}"#);
    let res = send_to(&state, req).await;
    assert_eq!(res.status, StatusCode::OK, "body: {}", res.body);
    let json = res.json();
    assert_eq!(json["theme"], "work");
    assert_eq!(json["safety"], false);
    for field in ["pain", "empathy", "krishna_intro", "verse_text", "meaning", "application", "conclusion", "chant", "healing_message"] {
        assert!(!json[field].as_str().unwrap_or("").is_empty(), "missing {}", field);
    }
    assert!(json["verse_text"].as_str().unwrap().contains("prescribed duty"));
    assert_eq!(json["pain"], "failing");
    assert!(json["empathy"].as_str().unwrap().starts_with("Failing is a heavy burden to carry."));
    assert!(json["tags"].as_array().is_some_and(|t| t.iter().any(|x| x == "results")));
    let spoken = json["healing_message"].as_str().unwrap();
    assert!(spoken.contains("Lord Krishna, the Supreme Personality of Godhead and the lover of every soul, says:"));
    assert!(spoken.ends_with("Let His name wash away this pain."));
}

#[tokio::test]
async fn demo_does_not_bypass_a_header_that_is_sent() {
    let dir = tempfile::tempdir().unwrap();
    let state = demo_state(dir.path());

    let forged = Req::new("GET", "/ghost?demo=true&query=duty").app("ghost:deadbeef").empty();
    assert_eq!(send_to(&state, forged).await.status, StatusCode::UNAUTHORIZED);

    let flight = Req::new("GET", "/ghost?demo=true&query=duty").app(&token("flight")).empty();
    assert_eq!(send_to(&state, flight).await.status, StatusCode::FORBIDDEN);

    let ghost = Req::new("GET", "/ghost?demo=true&query=prescribed%20duty").app(&token("ghost")).empty();
    assert_eq!(send_to(&state, ghost).await.status, StatusCode::OK);
}
