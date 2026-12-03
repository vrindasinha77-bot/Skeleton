//! BookMyFlight through the real router: the page route, the Translator on
//! `/flight/book`, the ledger view, and the demo identity tokens.

use crate::flight_handlers::LEDGER_LIMIT;
use crate::flight_translator::{today_utc, Date};
use crate::test_helpers::{send, send_to, signature_hex, test_state, token, Req, TestResponse};
use crate::AppState;
use axum::http::StatusCode;
use serde_json::{json, Value};
use std::fs;

const FLIGHT_HTML: &str = "<!doctype html><title>BookMyFlight</title><main id=\"app\"></main>";

fn demo_state(dir: &std::path::Path) -> AppState {
    let mut state = test_state(dir);
    state.demo_mode = true;
    state
}

/// A date `days` from today, in the form the Translator standardizes to.
fn in_days(days: i64) -> String {
    Date::from_days(today_utc().to_days() + days).iso()
}

fn trip(extra: Value) -> String {
    let mut body = json!({
        "passenger_name": "Asha Rao",
        "seat": "14a",
        "amount": 199.5,
        "flight_number": "bm 402",
        "origin": "del",
        "destination": "bom",
        "date": in_days(10),
    });
    for (key, value) in extra.as_object().cloned().unwrap_or_default() {
        body[key] = value;
    }
    body.to_string()
}

fn book(state: &AppState, body: String) -> impl std::future::Future<Output = TestResponse> {
    let req = Req::new("POST", "/flight/book").app(&token("flight")).json().body(body);
    let state = state.clone();
    async move { send_to(&state, req).await }
}

fn get_with(state: &AppState, path: &str, identity: Option<&str>) -> impl std::future::Future<Output = TestResponse> {
    let req = match identity {
        Some(id) => Req::new("GET", path).app(id).empty(),
        None => Req::new("GET", path).empty(),
    };
    let state = state.clone();
    async move { send_to(&state, req).await }
}

fn nothing_was_written(state: &AppState) -> bool {
    state.query_storage.range_entries().is_empty() && state.flight_brain.is_empty()
}

// ---- /flight/ui ----

#[tokio::test]
async fn flight_ui_serves_flight_html_and_only_to_get() {
    let data = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let public = root.path().join("public");
    fs::create_dir_all(&public).unwrap();
    fs::write(public.join("flight.html"), FLIGHT_HTML).unwrap();
    fs::write(public.join("index.html"), "story").unwrap();
    let router = crate::blackbox::with_blackbox(crate::routes_with_public(test_state(data.path()), &public));

    let res = send(router.clone(), Req::new("GET", "/flight/ui").empty()).await;
    assert_eq!(res.status, StatusCode::OK, "body: {}", res.body);
    assert_eq!(res.body, FLIGHT_HTML);
    let content_type = res.headers.get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("");
    assert!(content_type.starts_with("text/html"), "{}", content_type);
    assert!(res.headers.get("x-request-id").is_some(), "the page goes through the Black Box layer");

    // The page needs no identity, and the story at `/` is untouched.
    assert_eq!(send(router.clone(), Req::new("GET", "/").empty()).await.body, "story");

    let post = send(router, Req::new("POST", "/flight/ui").json().body("{}")).await;
    assert_eq!(post.status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(post.json()["error"]["code"], "METHOD_NOT_ALLOWED");
}

#[tokio::test]
async fn flight_ui_without_the_file_is_a_polite_404() {
    let data = tempfile::tempdir().unwrap();
    let public = tempfile::tempdir().unwrap();
    let router = crate::blackbox::with_blackbox(crate::routes_with_public(test_state(data.path()), public.path()));
    let res = send(router, Req::new("GET", "/flight/ui").empty()).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    let json = res.json();
    assert_eq!((json["app"].as_str(), json["error"]["code"].as_str()), (Some("flight"), Some("ROUTE_NOT_FOUND")));
}

// ---- the Translator on /flight/book ----

#[tokio::test]
async fn a_booking_with_flight_details_is_standardized_and_proven_in_the_response() {
    let dir = tempfile::tempdir().unwrap();
    let state = test_state(dir.path());
    let date = in_days(10);
    let res = book(&state, trip(json!({}))).await;
    assert_eq!(res.status, StatusCode::OK, "body: {}", res.body);
    let json = res.json();

    assert_eq!(json["status"], "success");
    let record_id = json["record_id"].as_u64().unwrap();
    let line = format!("Asha Rao -> Seat 14A, flight BM402 DEL-BOM on {}", date);
    assert_eq!(json["raw_file_data"], format!("[{}] | [flight] | [{}]\n", record_id, line));
    assert_eq!(json["booking"], json!({
        "passenger_name": "Asha Rao", "seat": "14A", "amount": 199.5,
        "flight_number": "BM402", "origin": "DEL", "destination": "BOM", "date": date,
    }));
    assert_eq!(json["brain"]["length"], 1);

    // Where the record landed is where the Range Map says it is.
    let (_, entry) = state.query_storage.range_entries().into_iter().find(|(seq, _)| *seq == record_id).unwrap();
    assert_eq!((json["storage"]["offset"].as_u64(), json["storage"]["length"].as_u64()), (Some(entry.offset), Some(entry.length)));

    let tx = state.flight_brain.pop_front().unwrap();
    assert_eq!((tx.tx_id, tx.payload.as_str(), tx.amount), (record_id, line.as_str(), 199.5));
}

#[tokio::test]
async fn the_old_request_shape_still_books_exactly_as_before() {
    let dir = tempfile::tempdir().unwrap();
    let state = test_state(dir.path());
    let res = book(&state, json!({ "passenger_name": "Asha", "seat": "14A", "amount": 10.0 }).to_string()).await;
    assert_eq!(res.status, StatusCode::OK, "body: {}", res.body);
    let json = res.json();
    assert!(json["raw_file_data"].as_str().unwrap().ends_with("[Asha -> Seat 14A]\n"));
    assert_eq!(json["booking"]["flight_number"], Value::Null);
    assert_eq!(json["booking"]["date"], Value::Null);
    assert_eq!(state.flight_brain.pop_front().unwrap().payload, "Asha -> Seat 14A");
}

#[tokio::test]
async fn control_characters_cannot_split_a_ledger_record_in_two() {
    let dir = tempfile::tempdir().unwrap();
    let state = test_state(dir.path());
    let res = book(&state, json!({ "passenger_name": "Asha\n[99] | [flight] | [forged]", "seat": "1A" }).to_string()).await;
    assert_eq!(res.status, StatusCode::OK);
    let raw = res.json()["raw_file_data"].as_str().unwrap().to_string();
    assert_eq!(raw.matches('\n').count(), 1, "one record, one line: {:?}", raw);
    assert!(raw.ends_with("]\n"));
}

#[tokio::test]
async fn a_rejected_booking_is_a_polite_422_and_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let state = test_state(dir.path());
    let cases = [
        ("flight number", json!({ "flight_number": "B" })),
        ("flight number digits", json!({ "flight_number": "BM12345" })),
        ("same airport", json!({ "origin": "DEL", "destination": "del" })),
        ("airport code", json!({ "origin": "DELHI" })),
        ("past date", json!({ "date": in_days(-5) })),
        ("far date", json!({ "date": in_days(400) })),
        ("impossible date", json!({ "date": "2027-02-30" })),
        ("not a date", json!({ "date": "next friday" })),
        ("name with digits", json!({ "passenger_name": "R2D2" })),
        ("empty name", json!({ "passenger_name": "   " })),
        ("bad seat", json!({ "seat": "99Z" })),
        ("negative amount", json!({ "amount": -1.0 })),
        ("huge amount", json!({ "amount": 1e12 })),
        ("missing detail", json!({ "date": Value::Null })),
    ];
    for (label, extra) in cases {
        let res = book(&state, trip(extra)).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}: {}", label, res.body);
        let json = res.json();
        assert_eq!(json["app"], "flight", "{}", label);
        assert_eq!(json["error"]["code"], "BOOKING_INVALID", "{}", label);
        assert_eq!(json["error"]["message"], "Booking details failed validation.", "{}", label);
        assert_eq!(json["error"]["retryable"], false, "{}", label);
        // The envelope never echoes what the user typed.
        assert!(!res.body.contains("R2D2") && !res.body.contains("next friday"), "{}: {}", label, res.body);
        assert!(nothing_was_written(&state), "{} wrote something", label);
    }
    // No record number was used up by the rejections.
    let ok = book(&state, trip(json!({}))).await;
    assert_eq!(ok.json()["record_id"], 1);
}

#[tokio::test]
async fn the_guard_still_comes_first_on_booking() {
    let dir = tempfile::tempdir().unwrap();
    let state = test_state(dir.path());
    let body = trip(json!({}));
    let ghost = send_to(&state, Req::new("POST", "/flight/book").app(&token("ghost")).json().body(body.clone())).await;
    assert_eq!((ghost.status, ghost.json()["error"]["code"].as_str().map(str::to_string)), (StatusCode::FORBIDDEN, Some("IDENTITY_MISMATCH".into())));
    let none = send_to(&state, Req::new("POST", "/flight/book").json().body(body.clone())).await;
    assert_eq!(none.status, StatusCode::UNAUTHORIZED);
    let forged = send_to(&state, Req::new("POST", "/flight/book").app("flight:00ff").json().body(body)).await;
    assert_eq!(forged.status, StatusCode::UNAUTHORIZED);
    assert!(nothing_was_written(&state));
    // Even a booking the Translator would reject is turned away by the Guard first.
    let bad = send_to(&state, Req::new("POST", "/flight/book").app(&token("ghost")).json().body(trip(json!({ "seat": "ZZ" })))).await;
    assert_eq!(bad.status, StatusCode::FORBIDDEN);
}

// ---- /flight/ledger ----

#[tokio::test]
async fn the_ledger_lists_the_brain_newest_first_with_the_raw_wal_records() {
    let dir = tempfile::tempdir().unwrap();
    let state = test_state(dir.path());

    let empty = get_with(&state, "/flight/ledger", Some(&token("flight"))).await;
    assert_eq!(empty.status, StatusCode::OK, "body: {}", empty.body);
    assert_eq!(empty.json()["brain"]["length"], 0);
    assert_eq!(empty.json()["storage"]["last_record_id"], Value::Null);

    for name in ["First", "Second", "Third"] {
        let res = book(&state, json!({ "passenger_name": name, "seat": "1A", "amount": 5.0 }).to_string()).await;
        assert_eq!(res.status, StatusCode::OK);
    }
    let res = get_with(&state, "/flight/ledger", Some(&token("flight"))).await;
    let json = res.json();
    assert_eq!((json["app"].as_str(), json["write_access"].as_bool()), (Some("flight"), Some(true)));
    assert_eq!(json["brain"]["structure"], "doubly linked list");
    assert_eq!((json["brain"]["length"].as_u64(), json["brain"]["shown"].as_u64()), (Some(3), Some(3)));
    assert_eq!((json["storage"]["range_map_entries"].as_u64(), json["storage"]["last_record_id"].as_u64()), (Some(3), Some(3)));
    let records = json["brain"]["records"].as_array().unwrap();
    let ids: Vec<u64> = records.iter().map(|r| r["tx_id"].as_u64().unwrap()).collect();
    assert_eq!(ids, vec![3, 2, 1]);
    assert_eq!(records[0]["payload"], "Third -> Seat 1A");
    assert_eq!(records[0]["raw_file_data"], "[3] | [flight] | [Third -> Seat 1A]\n");
    assert_eq!(records[0]["amount"], 5.0);
    assert!(records[0]["timestamp"].as_u64().unwrap() > 0);
}

#[tokio::test]
async fn the_ledger_shows_only_the_newest_records_but_counts_them_all() {
    let dir = tempfile::tempdir().unwrap();
    let state = test_state(dir.path());
    let total = LEDGER_LIMIT + 3;
    for i in 0..total {
        let res = book(&state, json!({ "passenger_name": format!("P{}", i), "seat": "1A" }).to_string()).await;
        assert_eq!(res.status, StatusCode::OK);
    }
    let json = get_with(&state, "/flight/ledger", Some(&token("flight"))).await.json();
    assert_eq!(json["brain"]["length"].as_u64(), Some(total as u64));
    assert_eq!(json["brain"]["shown"].as_u64(), Some(LEDGER_LIMIT as u64));
    assert_eq!(json["brain"]["records"][0]["tx_id"].as_u64(), Some(total as u64));
    assert_eq!(json["storage"]["range_map_entries"].as_u64(), Some(total as u64));
}

#[tokio::test]
async fn the_ledger_is_for_the_flight_identity_only() {
    let dir = tempfile::tempdir().unwrap();
    let state = test_state(dir.path());
    let ghost = get_with(&state, "/flight/ledger", Some(&token("ghost"))).await;
    assert_eq!(ghost.status, StatusCode::FORBIDDEN);
    assert_eq!(ghost.json()["error"]["code"], "IDENTITY_MISMATCH");
    assert_eq!(get_with(&state, "/flight/ledger", None).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(get_with(&state, "/flight/ledger", Some("flight:00")).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(get_with(&state, "/flight/ledger?demo=true", None).await.status, StatusCode::UNAUTHORIZED, "the Ghost demo flag opens nothing here");
    let post = send_to(&state, Req::new("POST", "/flight/ledger").app(&token("flight")).json().body("{}")).await;
    assert_eq!(post.status, StatusCode::METHOD_NOT_ALLOWED);
}

// ---- /flight/demo-tokens ----

#[tokio::test]
async fn demo_tokens_do_not_exist_unless_demo_mode_is_on() {
    let dir = tempfile::tempdir().unwrap();
    let state = test_state(dir.path());
    let res = get_with(&state, "/flight/demo-tokens", None).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    let json = res.json();
    assert_eq!((json["app"].as_str(), json["error"]["code"].as_str()), (Some("flight"), Some("ROUTE_NOT_FOUND")));
    assert!(!res.body.contains(&signature_hex("flight")) && !res.body.contains(&signature_hex("ghost")));
}

#[tokio::test]
async fn demo_tokens_are_the_real_signed_identities_and_the_guard_still_judges_them() {
    let dir = tempfile::tempdir().unwrap();
    let state = demo_state(dir.path());
    let res = get_with(&state, "/flight/demo-tokens", None).await;
    assert_eq!(res.status, StatusCode::OK, "body: {}", res.body);
    assert_eq!(res.headers.get("cache-control").and_then(|v| v.to_str().ok()), Some("no-store"));
    let json = res.json();
    assert_eq!(json["demo"], true);
    let flight = json["tokens"]["flight"].as_str().unwrap().to_string();
    let ghost = json["tokens"]["ghost"].as_str().unwrap().to_string();
    assert_eq!((flight.clone(), ghost.clone()), (token("flight"), token("ghost")));

    // Flight may write, and is told so.
    let runway = get_with(&state, "/flight", Some(&flight)).await;
    assert_eq!((runway.status, runway.json()["write_access"].as_bool()), (StatusCode::OK, Some(true)));
    assert_eq!(book(&state, trip(json!({}))).await.status, StatusCode::OK);
    // Ghost may not use the flight routes, and is read-only on its own.
    assert_eq!(get_with(&state, "/flight", Some(&ghost)).await.status, StatusCode::FORBIDDEN);
    let ghost_door = get_with(&state, "/ghost", Some(&ghost)).await;
    assert_eq!((ghost_door.status, ghost_door.json()["write_access"].as_bool()), (StatusCode::OK, Some(false)));
    // The token is not the way in without the header: the Ghost demo flag does not apply to /flight.
    assert_eq!(get_with(&state, "/flight?demo=true", None).await.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn the_ghost_demo_is_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let state = demo_state(dir.path());
    let res = get_with(&state, "/ghost?demo=true&query=prescribed%20duty", None).await;
    assert_eq!(res.status, StatusCode::OK, "body: {}", res.body);
    assert_eq!((res.json()["verse_id"].as_str(), res.json()["write_access"].as_bool()), (Some("BG2.47"), Some(false)));
}
