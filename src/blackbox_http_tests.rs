//! Black Box Recorder behaviour through the real router (Requirements 3-13).

use crate::blackbox::test_support::{capture, install_panic_hook_once, records_for};
use crate::bus::BusEvent;
use crate::reader_index::{IndexEntry, ReaderIndex};
use crate::test_helpers::{
    send, send_to, signature_hex, test_state, token, FailingBus, FailingVoice, RecordingBus, Req,
    TestResponse,
};
use axum::http::StatusCode;
use axum::routing::get;
use proptest::prelude::*;
use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;

fn booking_body(name: &str, seat: &str) -> String {
    serde_json::json!({ "passenger_name": name, "seat": seat }).to_string()
}

fn assert_envelope(res: &TestResponse, status: u16, code: &str, app: &str) {
    assert_eq!(res.status.as_u16(), status, "code {} body: {}", code, res.body);
    assert_eq!(res.headers["content-type"], "application/json", "code {}", code);
    let json = res.json();
    assert_eq!(json["app"], app, "code {} body: {}", code, res.body);
    assert_eq!(json["error"]["code"], code, "body: {}", res.body);
    let request_id = res.headers["x-request-id"].to_str().unwrap();
    assert_eq!(json["error"]["request_id"], request_id);
    let retryable = json["error"].get("retryable");
    if app == "flight" {
        let expected = code == "STORAGE_WRITE_FAILED" || code == "VOICE_PROVIDER_FAILED";
        assert_eq!(retryable.and_then(|v| v.as_bool()), Some(expected), "code {}", code);
    } else {
        assert!(retryable.is_none(), "code {}", code);
    }
}

async fn panicking() -> &'static str {
    panic!("boom-secret-panic")
}

// Every row of the Requirement 6 code table that a request can reach.
// WRITE_FORBIDDEN is unreachable through routes (route binding rejects a Ghost
// identity on /flight first); its envelope is covered by Property 4.
#[tokio::test]
async fn every_reachable_error_code_through_the_router() {
    let dir = tempfile::tempdir().unwrap();
    let state = test_state(dir.path());
    let ghost = token("ghost");
    let flight = token("flight");

    let res = send_to(&state, Req::new("GET", "/ghost").empty()).await;
    assert_envelope(&res, 401, "IDENTITY_MISSING", "ghost");

    let res = send_to(&state, Req::new("GET", "/ghost").app("ghost-without-colon").empty()).await;
    assert_envelope(&res, 400, "IDENTITY_MALFORMED", "ghost");

    let res = send_to(&state, Req::new("GET", "/ghost").app("ghost:00ff").empty()).await;
    assert_envelope(&res, 401, "IDENTITY_INVALID", "ghost");

    // The signature is authentic, so the Flight envelope is used.
    let res = send_to(&state, Req::new("GET", "/ghost").app(&flight).empty()).await;
    assert_envelope(&res, 403, "IDENTITY_MISMATCH", "flight");

    let res = send_to(&state, Req::new("POST", "/flight/book").app(&flight).json().body("not json")).await;
    assert_envelope(&res, 400, "BODY_INVALID", "flight");

    let res = send_to(&state, Req::new("POST", "/flight/book").app(&flight).json().body(r#"{"passenger_name":"A"}"#)).await;
    assert_envelope(&res, 422, "BODY_INVALID", "flight");

    let res = send_to(&state, Req::new("POST", "/flight/book").app(&flight).body(booking_body("A", "1A"))).await;
    assert_envelope(&res, 415, "MEDIA_TYPE_UNSUPPORTED", "flight");

    let res = send_to(&state, Req::new("DELETE", "/flight/book").app(&flight).empty()).await;
    assert_envelope(&res, 405, "METHOD_NOT_ALLOWED", "flight");
    assert!(res.headers.get("allow").is_some(), "Allow header must survive");

    let big = vec![b'a'; crate::MAX_AUDIO_BYTES + 1];
    let res = send_to(&state, Req::new("POST", "/ghost/voice").app(&ghost).body(big)).await;
    assert_envelope(&res, 413, "BODY_TOO_LARGE", "ghost");

    let res = send_to(&state, Req::new("POST", "/ghost/voice").app(&ghost).body(Vec::new())).await;
    assert_envelope(&res, 400, "AUDIO_EMPTY", "ghost");

    let res = send_to(&state, Req::new("POST", "/ghost/voice").app(&ghost).body(vec![0xFF, 0xFE])).await;
    assert_envelope(&res, 415, "AUDIO_UNSUPPORTED", "ghost");

    let res = send_to(&state, Req::new("POST", "/ghost/voice").app(&ghost).body("   ")).await;
    assert_envelope(&res, 422, "NO_SPEECH", "ghost");

    let res = send_to(&state, Req::new("GET", "/ghost?query=zzzzqqqq").app(&ghost).empty()).await;
    assert_envelope(&res, 404, "VERSE_NOT_FOUND", "ghost");

    let res = send_to(&state, Req::new("GET", "/ghost/read/999").app(&ghost).empty()).await;
    assert_envelope(&res, 404, "RECORD_NOT_FOUND", "ghost");

    let res = send_to(&state, Req::new("GET", "/nowhere").empty()).await;
    assert_envelope(&res, 404, "ROUTE_NOT_FOUND", "unknown");

    state.cmd_storage.faults().fail_appends.store(true, Ordering::SeqCst);
    let res = send_to(&state, Req::new("POST", "/flight/book").app(&flight).json().body(booking_body("A", "1A"))).await;
    assert_envelope(&res, 500, "STORAGE_WRITE_FAILED", "flight");
    state.cmd_storage.faults().fail_appends.store(false, Ordering::SeqCst);

    let mut failing_voice = state.clone();
    failing_voice.voice = Arc::new(FailingVoice);
    let res = send_to(&failing_voice, Req::new("POST", "/ghost/voice").app(&ghost).body("duty")).await;
    assert_envelope(&res, 502, "VOICE_PROVIDER_FAILED", "ghost");
}

#[tokio::test]
async fn ghost_messages_are_in_persona_and_flight_messages_are_plain() {
    let dir = tempfile::tempdir().unwrap();
    let state = test_state(dir.path());
    let res = send_to(&state, Req::new("GET", "/ghost/read/4242").app(&token("ghost")).empty()).await;
    assert_eq!(res.json()["error"]["message"], "Nothing lives at that number. Yet.");
    let res = send_to(&state, Req::new("POST", "/flight/book").app(&token("flight")).json().body("x")).await;
    assert_eq!(res.json()["error"]["message"], "Request body is invalid.");
}

#[tokio::test]
async fn request_id_is_reused_when_valid_and_generated_otherwise() {
    let dir = tempfile::tempdir().unwrap();
    let state = test_state(dir.path());
    let res = send_to(&state, Req::new("GET", "/ghost").app(&token("ghost")).id("client-abc_1").empty()).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.headers["x-request-id"], "client-abc_1");

    let res = send_to(&state, Req::new("GET", "/ghost").app(&token("ghost")).id("bad id!").empty()).await;
    let generated = res.headers["x-request-id"].to_str().unwrap();
    assert_ne!(generated, "bad id!");
    assert!(crate::blackbox::context::is_valid_request_id(generated));
}

#[tokio::test]
async fn access_record_is_written_once_with_level_app_and_code() {
    capture();
    let dir = tempfile::tempdir().unwrap();
    let state = test_state(dir.path());
    let id = "t-access-404";
    send_to(&state, Req::new("GET", "/ghost/read/999?secret=q").app(&token("ghost")).id(id).empty()).await;

    let access: Vec<String> = records_for(id).into_iter().filter(|l| l.contains("access method=")).collect();
    assert_eq!(access.len(), 1, "records: {:?}", records_for(id));
    let line = &access[0];
    assert!(line.contains(" WARN "));
    assert!(line.contains(" app=ghost "));
    assert!(line.contains("path=/ghost/read/999 status=404 code=RECORD_NOT_FOUND"));
    assert!(!line.contains("secret"), "query string must not be logged");
    // 9.5: the reader-index miss is logged at info, separately from the 404.
    assert!(records_for(id).iter().any(|l| l.contains(" INFO ") && l.contains("not in reader index")));
}

#[tokio::test]
async fn unauthenticated_requests_are_logged_as_unauthenticated() {
    capture();
    let dir = tempfile::tempdir().unwrap();
    let state = test_state(dir.path());
    let id = "t-unauth-1";
    send_to(&state, Req::new("GET", "/flight").app("flight:00").id(id).empty()).await;
    let access = records_for(id).into_iter().find(|l| l.contains("access method=")).unwrap();
    assert!(access.contains(" app=unauthenticated "));
    assert!(access.contains("code=IDENTITY_INVALID"));
}

#[tokio::test]
async fn panic_in_a_handler_returns_500_and_the_server_keeps_serving() {
    capture();
    install_panic_hook_once();
    let dir = tempfile::tempdir().unwrap();
    let state = test_state(dir.path());
    let router = crate::blackbox::with_blackbox(
        crate::routes(state).route("/ghost/__panic", get(panicking)),
    );

    let id = "t-panic-1";
    let res = send(router.clone(), Req::new("GET", "/ghost/__panic").id(id).empty()).await;
    assert_envelope(&res, 500, "INTERNAL_ERROR", "ghost");
    assert!(!res.body.contains("boom"), "panic text leaked: {}", res.body);
    let logged = records_for(id);
    assert!(
        logged.iter().any(|l| l.contains(" ERROR ") && l.contains("panic at") && l.contains("boom-secret-panic")),
        "records: {:?}",
        logged
    );

    let res = send(router, Req::new("GET", "/ghost").app(&token("ghost")).empty()).await;
    assert_eq!(res.status, StatusCode::OK);
}

#[tokio::test]
async fn sensitive_data_never_reaches_the_log() {
    let sink = capture();
    let dir = tempfile::tempdir().unwrap();
    let state = test_state(dir.path());
    let ghost = token("ghost");
    let flight = token("flight");

    let requests = vec![
        ("t-sens-book", Req::new("POST", "/flight/book").app(&flight).id("t-sens-book").json().body(booking_body("Zephyrine-Quill", "7Z"))),
        ("t-sens-voice", Req::new("POST", "/ghost/voice").app(&ghost).id("t-sens-voice").body("my-unique-sorrow prescribed duty")),
        ("t-sens-query", Req::new("GET", "/ghost?query=hidden-query-word").app(&ghost).id("t-sens-query").empty()),
        ("t-sens-path", Req::new("GET", "/ghost/%0Aforged%0D").app(&ghost).id("t-sens-path").empty()),
        ("t-sens-badjson", Req::new("POST", "/flight/book").app(&flight).id("t-sens-badjson").json().body(r#"{"passenger_name":"Leakme-Value","seat":12}"#)),
    ];
    let ids: Vec<&str> = requests.iter().map(|(id, _)| *id).collect();
    for (_, req) in requests {
        send_to(&state, req).await;
    }

    let all = sink.records();
    for secret in [
        "Zephyrine",
        "my-unique-sorrow",
        "hidden-query-word",
        "Leakme-Value",
        signature_hex("ghost").as_str(),
        signature_hex("flight").as_str(),
    ] {
        assert!(!all.iter().any(|l| l.contains(secret)), "log leaked {:?}", secret);
    }
    for id in ids {
        let lines = records_for(id);
        assert!(lines.iter().any(|l| l.contains("access method=")), "no access record for {}", id);
        assert!(lines.iter().all(|l| !l.chars().any(|c| c.is_control())), "control char in {}", id);
    }
}

#[tokio::test]
async fn failed_bus_publish_is_logged_and_the_booking_still_succeeds() {
    capture();
    let dir = tempfile::tempdir().unwrap();
    let mut state = test_state(dir.path());
    state.bus = Arc::new(FailingBus);
    let id = "t-bus-fail";
    let res = send_to(&state, Req::new("POST", "/flight/book").app(&token("flight")).id(id).json().body(booking_body("A", "1A"))).await;

    assert_eq!(res.status, StatusCode::OK);
    let seq = res.json()["record_id"].as_u64().unwrap();
    let needle = format!("flight booking seq={}: bus publish failed", seq);
    assert!(records_for(id).iter().any(|l| l.contains(" WARN ") && l.contains(&needle)), "records: {:?}", records_for(id));
}

#[tokio::test]
async fn failed_read_back_returns_null_and_is_logged() {
    capture();
    let dir = tempfile::tempdir().unwrap();
    let state = test_state(dir.path());
    state.cmd_storage.faults().fail_reads.store(true, Ordering::SeqCst);
    let id = "t-readback";
    let res = send_to(&state, Req::new("POST", "/flight/book").app(&token("flight")).id(id).json().body(booking_body("A", "1A"))).await;

    assert_eq!(res.status, StatusCode::OK);
    let json = res.json();
    assert!(json["raw_file_data"].is_null(), "body: {}", res.body);
    let seq = json["record_id"].as_u64().unwrap();
    let needle = format!("flight booking seq={}: committed but read-back failed", seq);
    assert!(records_for(id).iter().any(|l| l.contains(" WARN ") && l.contains(&needle)));
}

#[tokio::test]
async fn records_written_before_a_restart_are_readable_after_seeding() {
    let dir = tempfile::tempdir().unwrap();
    let record_id = {
        let state = test_state(dir.path());
        let res = send_to(&state, Req::new("POST", "/flight/book").app(&token("flight")).json().body(booking_body("Before-Restart", "3C"))).await;
        res.json()["record_id"].as_u64().unwrap()
    };

    // Fresh process state on the same data directory, as after a restart.
    let state = test_state(dir.path());
    let read = || Req::new("GET", &format!("/ghost/read/{}", record_id)).app(&token("ghost")).empty();
    assert_eq!(send_to(&state, read()).await.status, StatusCode::NOT_FOUND);

    assert_eq!(crate::seed_reader_index(&state.query_storage, &state.reader_index), 1);
    let res = send_to(&state, read()).await;
    assert_eq!(res.status, StatusCode::OK, "body: {}", res.body);
    assert!(res.json()["data"].as_str().unwrap().contains("Before-Restart -> Seat 3C"));
}

// Feature: black-box-recorder, Property 8: Published bus events match the storage engine's own record of each booking
proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]
    #[test]
    fn prop_bus_events_match_storage(bookings in proptest::collection::vec(("[A-Za-z ]{1,20}", "[0-9]{1,2}[A-F]"), 1..4)) {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut state = test_state(dir.path());
        let bus = Arc::new(RecordingBus::default());
        state.bus = bus.clone();

        rt.block_on(async {
            for (name, seat) in &bookings {
                let req = Req::new("POST", "/flight/book").app(&token("flight")).json().body(booking_body(name, seat));
                assert_eq!(send_to(&state, req).await.status, StatusCode::OK);
            }
        });

        let storage: BTreeMap<u64, IndexEntry> = state
            .query_storage
            .range_entries()
            .into_iter()
            .map(|(seq, e)| (seq, IndexEntry { offset: e.offset, length: e.length }))
            .collect();
        let events = bus.events.lock().clone();
        prop_assert_eq!(events.len(), bookings.len());

        let index = ReaderIndex::new();
        for event in &events {
            if let BusEvent::RangeUpdate { seq, offset, length } = event {
                prop_assert_eq!(storage.get(seq), Some(&IndexEntry { offset: *offset, length: *length }));
            }
            index.apply_event(event);
        }
        prop_assert_eq!(index.snapshot(), storage);
    }
}