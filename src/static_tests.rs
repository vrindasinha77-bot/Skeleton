//! Static file serving from the public directory (frontend-ui-story, Requirements 1 and 2).

use crate::test_helpers::{send, test_state, Req, TestResponse};
use axum::Router;
use proptest::prelude::*;
use std::fs;
use std::path::Path;

const INDEX_HTML: &str = "<!doctype html><title>Story</title><main id=\"stage\"></main>";
const SECRET: &str = "OUTSIDE-PUBLIC-SECRET-7f3a9c";

/// A data dir for storage, plus a site root holding `public/` and, next to it,
/// a secret file that must never be served.
struct Site {
    _data: tempfile::TempDir,
    root: tempfile::TempDir,
    router: Router,
}

fn site() -> Site {
    let data = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let public = root.path().join("public");
    fs::create_dir_all(public.join("assets")).unwrap();
    fs::write(public.join("index.html"), INDEX_HTML).unwrap();
    fs::write(public.join("styles.css"), "body { color: black; }").unwrap();
    fs::write(public.join("app.js"), "export const x = 1;").unwrap();
    fs::write(root.path().join("secret.txt"), SECRET).unwrap();
    let router = crate::blackbox::with_blackbox(crate::routes_with_public(test_state(data.path()), &public));
    Site { _data: data, root, router }
}

async fn get(site: &Site, uri: &str) -> TestResponse {
    send(site.router.clone(), Req::new("GET", uri).empty()).await
}

fn content_type(res: &TestResponse) -> String {
    res.headers.get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_string()
}

#[tokio::test]
async fn root_serves_index_html() {
    let site = site();
    let res = get(&site, "/").await;
    assert_eq!(res.status.as_u16(), 200);
    assert_eq!(res.body, INDEX_HTML);
    assert!(content_type(&res).starts_with("text/html"), "{}", content_type(&res));
    assert!(res.headers.get("x-request-id").is_some(), "static requests go through the black box layer");
}

#[tokio::test]
async fn assets_get_content_types_from_their_extension() {
    let site = site();
    let css = get(&site, "/styles.css").await;
    assert_eq!(css.status.as_u16(), 200);
    assert!(content_type(&css).starts_with("text/css"), "{}", content_type(&css));
    let js = get(&site, "/app.js").await;
    assert_eq!(js.status.as_u16(), 200);
    assert!(content_type(&js).contains("javascript"), "{}", content_type(&js));
}

#[tokio::test]
async fn api_routes_keep_precedence_over_static_files() {
    let site = site();
    // Same envelope the API returned before static serving existed.
    let res = get(&site, "/ghost").await;
    assert_eq!(res.status.as_u16(), 401);
    assert_eq!(res.json()["error"]["code"], "IDENTITY_MISSING");
    let res = send(site.router.clone(), Req::new("GET", "/ghost").app(&crate::test_helpers::token("ghost")).empty()).await;
    assert_eq!(res.status.as_u16(), 200);
    assert_eq!(res.json()["app"], "ghost");
}

#[tokio::test]
async fn missing_static_file_returns_the_json_envelope() {
    let site = site();
    let res = get(&site, "/assets/avatar-girl.jpg").await;
    assert_eq!(res.status.as_u16(), 404);
    assert_eq!(res.json()["error"]["code"], "ROUTE_NOT_FOUND");
}

#[tokio::test]
async fn traversal_paths_never_reach_files_outside_public() {
    let site = site();
    assert!(site.root.path().join("secret.txt").exists());
    for uri in ["/../secret.txt", "/%2e%2e/secret.txt", "/%2E%2E/secret.txt", "/..%2fsecret.txt", "/..%5csecret.txt", "/assets/../../secret.txt"] {
        let res = get(&site, uri).await;
        assert_ne!(res.status.as_u16(), 200, "{} was served", uri);
        assert!(!res.body.contains(SECRET), "{} leaked the secret", uri);
    }
}

#[test]
fn missing_public_dir_still_builds_a_router() {
    let data = tempfile::tempdir().unwrap();
    let _router = crate::routes_with_public(test_state(data.path()), Path::new("does-not-exist-anywhere"));
}

fn segment() -> impl Strategy<Value = &'static str> {
    proptest::sample::select(vec![
        "..", "%2e%2e", "%2E%2E", ".%2e", "%2e.", "..%2f", "..%5c", "%5c", "%2f", "secret.txt",
        "public", "assets", "C:", "C%3a", ".", "a", "index.html", "",
    ])
}

// Feature: frontend-ui-story, Property 2: No traversal escapes Public_Dir
proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]
    #[test]
    fn prop_no_traversal_escapes_public(segments in proptest::collection::vec(segment(), 1..6)) {
        let uri = format!("/{}", segments.join("/"));
        prop_assume!(uri.parse::<axum::http::Uri>().is_ok());
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let site = site();
        let res = rt.block_on(get(&site, &uri));
        prop_assert!(!res.body.contains(SECRET), "{} leaked the secret", uri);
    }
}