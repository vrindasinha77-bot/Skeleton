//! Shared helpers for router-level tests.

use crate::app_id::generate_signature;
use crate::bus::{BusError, BusEvent, InMemoryBus, RangeUpdateBus};
use crate::cqrs_storage::{CommandStorage, QueryStorage};
use crate::flight_brain::FlightBrain;
use crate::ghost_brain::GhostBrain;
use crate::reader_index::ReaderIndex;
use crate::storage::StorageEngine;
use crate::voice::{MockVoiceEngine, VoiceEngine, VoiceError};
use crate::AppState;
use async_trait::async_trait;
use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use parking_lot::Mutex;
use serde_json::Value;
use std::path::Path;
use std::sync::Arc;
use tower::ServiceExt;

pub fn token(app: &str) -> String {
    generate_signature(app).expect("HMAC accepts any key length")
}

/// Hex part of a token, to check it never reaches a log record.
pub fn signature_hex(app: &str) -> String {
    token(app).split(':').nth(1).unwrap().to_string()
}

/// A full app state on a temp directory, with one known verse.
pub fn test_state(dir: &Path) -> AppState {
    let engine = Arc::new(Mutex::new(StorageEngine::new(dir).expect("engine")));
    let brain = GhostBrain::new();
    brain.add_node(
        "BG2.47".into(),
        2,
        47,
        "You have a right to perform your prescribed duty, but not to the fruits of action.".into(),
    );
    AppState {
        cmd_storage: CommandStorage::new(engine.clone()),
        query_storage: QueryStorage::new(engine),
        bus: Arc::new(InMemoryBus::new(8)),
        reader_index: ReaderIndex::new(),
        ghost_brain: Arc::new(brain),
        voice: Arc::new(MockVoiceEngine::new()),
        flight_brain: Arc::new(FlightBrain::new()),
        demo_mode: false,
    }
}

pub struct TestResponse {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: String,
}

impl TestResponse {
    pub fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or(Value::Null)
    }
}

/// Request builder: `x_app_id`, `request_id` and `content_type` are optional.
pub struct Req {
    builder: axum::http::request::Builder,
}

impl Req {
    pub fn new(method: &str, uri: &str) -> Self {
        Self { builder: Request::builder().method(method).uri(uri) }
    }

    pub fn app(mut self, x_app_id: &str) -> Self {
        self.builder = self.builder.header("X-App-Id", x_app_id);
        self
    }

    pub fn id(mut self, request_id: &str) -> Self {
        self.builder = self.builder.header("X-Request-Id", request_id);
        self
    }

    pub fn json(mut self) -> Self {
        self.builder = self.builder.header("Content-Type", "application/json");
        self
    }

    pub fn body(self, body: impl Into<Body>) -> Request<Body> {
        self.builder.body(body.into()).unwrap()
    }

    pub fn empty(self) -> Request<Body> {
        self.body(Body::empty())
    }
}

pub async fn send(router: Router, req: Request<Body>) -> TestResponse {
    let response = router.oneshot(req).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    TestResponse { status, headers, body: String::from_utf8_lossy(&bytes).to_string() }
}

pub async fn send_to(state: &AppState, req: Request<Body>) -> TestResponse {
    send(crate::build_router(state.clone()), req).await
}

/// A bus whose publish always fails.
pub struct FailingBus;

impl RangeUpdateBus for FailingBus {
    fn publish(&self, _event: BusEvent) -> Result<(), BusError> {
        Err(BusError::PublishFailed("injected publish failure".into()))
    }

    fn subscribe(&self) -> tokio::sync::broadcast::Receiver<BusEvent> {
        tokio::sync::broadcast::channel(1).1
    }
}

/// A bus that remembers every published event.
#[derive(Default)]
pub struct RecordingBus {
    pub events: Mutex<Vec<BusEvent>>,
}

impl RangeUpdateBus for RecordingBus {
    fn publish(&self, event: BusEvent) -> Result<(), BusError> {
        self.events.lock().push(event);
        Ok(())
    }

    fn subscribe(&self) -> tokio::sync::broadcast::Receiver<BusEvent> {
        tokio::sync::broadcast::channel(1).1
    }
}

/// A voice engine whose provider always fails.
pub struct FailingVoice;

#[async_trait]
impl VoiceEngine for FailingVoice {
    async fn speech_to_text(&self, _audio: Vec<u8>) -> Result<String, VoiceError> {
        Err(VoiceError::Provider("quota exceeded".into()))
    }

    async fn text_to_speech(&self, _text: &str) -> Result<Vec<u8>, VoiceError> {
        Err(VoiceError::Provider("quota exceeded".into()))
    }
}