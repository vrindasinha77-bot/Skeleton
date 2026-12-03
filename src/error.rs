//! The central error type and the per-app JSON error envelopes (Pillar 6).
//!
//! Every failure becomes an `AppError`. The client sees a stable code and a
//! fixed message chosen by code and app; the internal detail is only logged.

use crate::blackbox::context::{self, RouteApp};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorCode {
    IdentityMissing,
    IdentityMalformed,
    IdentityInvalid,
    IdentityMismatch,
    WriteForbidden,
    StorageWriteFailed,
    BodyInvalid,
    /// The body parsed, but the booking details failed the Translator.
    BookingInvalid,
    BodyTooLarge,
    AudioEmpty,
    AudioUnsupported,
    NoSpeech,
    VoiceProviderFailed,
    VerseNotFound,
    RecordNotFound,
    RouteNotFound,
    MethodNotAllowed,
    MediaTypeUnsupported,
    InternalError,
}

impl ErrorCode {
    #[cfg(test)]
    pub const ALL: [ErrorCode; 19] = [
        ErrorCode::IdentityMissing,
        ErrorCode::IdentityMalformed,
        ErrorCode::IdentityInvalid,
        ErrorCode::IdentityMismatch,
        ErrorCode::WriteForbidden,
        ErrorCode::StorageWriteFailed,
        ErrorCode::BodyInvalid,
        ErrorCode::BookingInvalid,
        ErrorCode::BodyTooLarge,
        ErrorCode::AudioEmpty,
        ErrorCode::AudioUnsupported,
        ErrorCode::NoSpeech,
        ErrorCode::VoiceProviderFailed,
        ErrorCode::VerseNotFound,
        ErrorCode::RecordNotFound,
        ErrorCode::RouteNotFound,
        ErrorCode::MethodNotAllowed,
        ErrorCode::MediaTypeUnsupported,
        ErrorCode::InternalError,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ErrorCode::IdentityMissing => "IDENTITY_MISSING",
            ErrorCode::IdentityMalformed => "IDENTITY_MALFORMED",
            ErrorCode::IdentityInvalid => "IDENTITY_INVALID",
            ErrorCode::IdentityMismatch => "IDENTITY_MISMATCH",
            ErrorCode::WriteForbidden => "WRITE_FORBIDDEN",
            ErrorCode::StorageWriteFailed => "STORAGE_WRITE_FAILED",
            ErrorCode::BodyInvalid => "BODY_INVALID",
            ErrorCode::BookingInvalid => "BOOKING_INVALID",
            ErrorCode::BodyTooLarge => "BODY_TOO_LARGE",
            ErrorCode::AudioEmpty => "AUDIO_EMPTY",
            ErrorCode::AudioUnsupported => "AUDIO_UNSUPPORTED",
            ErrorCode::NoSpeech => "NO_SPEECH",
            ErrorCode::VoiceProviderFailed => "VOICE_PROVIDER_FAILED",
            ErrorCode::VerseNotFound => "VERSE_NOT_FOUND",
            ErrorCode::RecordNotFound => "RECORD_NOT_FOUND",
            ErrorCode::RouteNotFound => "ROUTE_NOT_FOUND",
            ErrorCode::MethodNotAllowed => "METHOD_NOT_ALLOWED",
            ErrorCode::MediaTypeUnsupported => "MEDIA_TYPE_UNSUPPORTED",
            ErrorCode::InternalError => "INTERNAL_ERROR",
        }
    }

    /// Default status. `BODY_INVALID` is also sent as 422, which only the
    /// middleware fallback does (it keeps Axum's original status).
    pub fn status(self) -> StatusCode {
        match self {
            ErrorCode::IdentityMissing | ErrorCode::IdentityInvalid => StatusCode::UNAUTHORIZED,
            ErrorCode::IdentityMalformed | ErrorCode::BodyInvalid | ErrorCode::AudioEmpty => {
                StatusCode::BAD_REQUEST
            }
            ErrorCode::IdentityMismatch | ErrorCode::WriteForbidden => StatusCode::FORBIDDEN,
            ErrorCode::StorageWriteFailed | ErrorCode::InternalError => {
                StatusCode::INTERNAL_SERVER_ERROR
            }
            ErrorCode::BodyTooLarge => StatusCode::PAYLOAD_TOO_LARGE,
            ErrorCode::AudioUnsupported | ErrorCode::MediaTypeUnsupported => {
                StatusCode::UNSUPPORTED_MEDIA_TYPE
            }
            ErrorCode::NoSpeech | ErrorCode::BookingInvalid => StatusCode::UNPROCESSABLE_ENTITY,
            ErrorCode::VoiceProviderFailed => StatusCode::BAD_GATEWAY,
            ErrorCode::VerseNotFound | ErrorCode::RecordNotFound | ErrorCode::RouteNotFound => {
                StatusCode::NOT_FOUND
            }
            ErrorCode::MethodNotAllowed => StatusCode::METHOD_NOT_ALLOWED,
        }
    }

    /// True only when repeating the identical request is safe and may succeed.
    pub fn retryable(self) -> bool {
        matches!(self, ErrorCode::StorageWriteFailed | ErrorCode::VoiceProviderFailed)
    }

    /// Short, in-persona lines for the Ghost Counselor.
    pub fn ghost_message(self) -> &'static str {
        match self {
            ErrorCode::IdentityMissing => "Who knocks without a name?",
            ErrorCode::IdentityMalformed => "That name means nothing to me.",
            ErrorCode::IdentityInvalid => "A false name fools no ghost.",
            ErrorCode::IdentityMismatch => "You wear the wrong mask for this door.",
            ErrorCode::WriteForbidden => "The dead do not write.",
            ErrorCode::StorageWriteFailed => "The record slipped into the dark.",
            ErrorCode::BodyInvalid => "Your words made no sense to me.",
            ErrorCode::BookingInvalid => "Those travel plans make no sense.",
            ErrorCode::BodyTooLarge => "You brought too much to this altar.",
            ErrorCode::AudioEmpty => "You sent silence.",
            ErrorCode::AudioUnsupported => "I cannot hear in that tongue.",
            ErrorCode::NoSpeech => "I heard only breath.",
            ErrorCode::VoiceProviderFailed => "The voice beyond went quiet.",
            ErrorCode::VerseNotFound => "Even the Gita is silent on this.",
            ErrorCode::RecordNotFound => "Nothing lives at that number. Yet.",
            ErrorCode::RouteNotFound => "No route matches this request.",
            ErrorCode::MethodNotAllowed => "Not that way.",
            ErrorCode::MediaTypeUnsupported => "I do not understand that shape.",
            ErrorCode::InternalError => "Something broke in the dark.",
        }
    }

    /// Plain messages, used by Flight and by the `unknown` envelope.
    pub fn plain_message(self) -> &'static str {
        match self {
            ErrorCode::IdentityMissing => "Missing X-App-Id header.",
            ErrorCode::IdentityMalformed => "Malformed or unknown X-App-Id.",
            ErrorCode::IdentityInvalid => "Invalid signature.",
            ErrorCode::IdentityMismatch => "Identity does not match route.",
            ErrorCode::WriteForbidden => "Write access denied by policy.",
            ErrorCode::StorageWriteFailed => "Storage write failed.",
            ErrorCode::BodyInvalid => "Request body is invalid.",
            ErrorCode::BookingInvalid => "Booking details failed validation.",
            ErrorCode::BodyTooLarge => "Request body exceeds the size limit.",
            ErrorCode::AudioEmpty => "Audio upload is empty.",
            ErrorCode::AudioUnsupported => "Unsupported audio format.",
            ErrorCode::NoSpeech => "No speech detected in audio.",
            ErrorCode::VoiceProviderFailed => "Voice provider failed.",
            ErrorCode::VerseNotFound => "No matching verse found.",
            ErrorCode::RecordNotFound => "Record not found or not yet synced.",
            ErrorCode::RouteNotFound => "No route matches this request.",
            ErrorCode::MethodNotAllowed => "Method not allowed.",
            ErrorCode::MediaTypeUnsupported => "Unsupported media type.",
            ErrorCode::InternalError => "Internal error.",
        }
    }
}

/// A failure on its way to becoming an HTTP response.
#[derive(Debug)]
pub struct AppError {
    pub code: ErrorCode,
    pub status: StatusCode,
    /// Logged only. Never sent to the client.
    pub detail: String,
}

impl AppError {
    pub fn new(code: ErrorCode, detail: impl Into<String>) -> Self {
        Self { code, status: code.status(), detail: detail.into() }
    }
}

/// Marks a response as already carrying an envelope, so the middleware
/// leaves it alone and can read the code for the access record.
#[derive(Clone, Copy, Debug)]
pub struct ErrorMarker {
    pub code: ErrorCode,
}

/// The envelope JSON. The message depends only on `code` and `app`.
pub fn envelope_body(code: ErrorCode, app: RouteApp, request_id: &str) -> Value {
    match app {
        RouteApp::Ghost => json!({
            "app": "ghost",
            "error": {
                "code": code.as_str(),
                "message": code.ghost_message(),
                "request_id": request_id,
            }
        }),
        RouteApp::Flight => json!({
            "app": "flight",
            "error": {
                "code": code.as_str(),
                "message": code.plain_message(),
                "request_id": request_id,
                "retryable": code.retryable(),
            }
        }),
        RouteApp::Unknown => json!({
            "app": "unknown",
            "error": {
                "code": code.as_str(),
                "message": code.plain_message(),
                "request_id": request_id,
            }
        }),
    }
}

/// A JSON envelope response, tagged with `ErrorMarker`.
pub fn render_envelope(code: ErrorCode, status: StatusCode, app: RouteApp, request_id: &str) -> Response {
    let mut response = (status, Json(envelope_body(code, app, request_id))).into_response();
    response.extensions_mut().insert(ErrorMarker { code });
    response
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let ctx = context::current();
        let (app, request_id) = ctx
            .as_ref()
            .map(|c| (c.envelope_app(), c.id.clone()))
            .unwrap_or((RouteApp::Unknown, String::new()));
        if self.status.is_server_error() {
            log::error!("{} {}: {}", self.status.as_u16(), self.code.as_str(), self.detail);
        } else {
            log::warn!("{} {}: {}", self.status.as_u16(), self.code.as_str(), self.detail);
        }
        render_envelope(self.code, self.status, app, &request_id)
    }
}

impl From<crate::wal_error::WalError> for AppError {
    fn from(e: crate::wal_error::WalError) -> Self {
        AppError::new(ErrorCode::StorageWriteFailed, format!("storage: {}", e))
    }
}

impl From<crate::voice::VoiceError> for AppError {
    fn from(e: crate::voice::VoiceError) -> Self {
        use crate::voice::VoiceError;
        match e {
            VoiceError::EmptyAudio => AppError::new(ErrorCode::AudioEmpty, "audio upload is empty"),
            VoiceError::UnsupportedAudio => {
                AppError::new(ErrorCode::AudioUnsupported, "audio could not be decoded")
            }
            VoiceError::EmptyText => AppError::new(ErrorCode::NoSpeech, "text to synthesize is empty"),
            VoiceError::Provider(detail) => {
                AppError::new(ErrorCode::VoiceProviderFailed, format!("voice provider: {}", detail))
            }
        }
    }
}

impl From<crate::bus::BusError> for AppError {
    fn from(e: crate::bus::BusError) -> Self {
        AppError::new(ErrorCode::InternalError, format!("bus: {:?}", e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voice::VoiceError;
    use http_body_util::BodyExt;
    use proptest::prelude::*;

    #[test]
    fn conversions_map_to_expected_codes() {
        let wal = AppError::from(crate::wal_error::WalError::RecoveryFailed);
        assert_eq!((wal.code, wal.status), (ErrorCode::StorageWriteFailed, StatusCode::INTERNAL_SERVER_ERROR));
        let cases = [
            (VoiceError::EmptyAudio, ErrorCode::AudioEmpty, 400),
            (VoiceError::UnsupportedAudio, ErrorCode::AudioUnsupported, 415),
            (VoiceError::EmptyText, ErrorCode::NoSpeech, 422),
            (VoiceError::Provider("x".into()), ErrorCode::VoiceProviderFailed, 502),
        ];
        for (err, code, status) in cases {
            let app = AppError::from(err);
            assert_eq!((app.code, app.status.as_u16()), (code, status));
        }
        let bus = AppError::from(crate::bus::BusError::PublishFailed("x".into()));
        assert_eq!(bus.code, ErrorCode::InternalError);
    }

    #[tokio::test]
    async fn detail_never_reaches_the_client() {
        let response = AppError::new(ErrorCode::StorageWriteFailed, "SECRET-DETAIL /etc/passwd").into_response();
        assert!(response.extensions().get::<ErrorMarker>().is_some());
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let text = String::from_utf8_lossy(&body);
        assert!(!text.contains("SECRET-DETAIL"));
        assert!(text.contains("STORAGE_WRITE_FAILED"));
    }

    #[tokio::test]
    async fn rendered_body_matches_envelope_body() {
        let response = render_envelope(ErrorCode::VerseNotFound, StatusCode::NOT_FOUND, RouteApp::Ghost, "r-9");
        assert_eq!(response.headers()["content-type"], "application/json");
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let parsed: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(parsed, envelope_body(ErrorCode::VerseNotFound, RouteApp::Ghost, "r-9"));
    }

    fn any_code() -> impl Strategy<Value = ErrorCode> {
        proptest::sample::select(ErrorCode::ALL.to_vec())
    }

    fn any_app() -> impl Strategy<Value = RouteApp> {
        proptest::sample::select(vec![RouteApp::Ghost, RouteApp::Flight, RouteApp::Unknown])
    }

    // Feature: black-box-recorder, Property 4: Envelope rendering is a pure function of code and app
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]
        #[test]
        fn prop_envelope_shape(code in any_code(), app in any_app(), request_id in "[A-Za-z0-9_-]{1,64}") {
            let body = envelope_body(code, app, &request_id);
            let error = &body["error"];
            prop_assert_eq!(body["app"].as_str(), Some(app.as_str()));
            prop_assert_eq!(error["code"].as_str(), Some(code.as_str()));
            prop_assert_eq!(error["request_id"].as_str(), Some(request_id.as_str()));
            let expected_message = match app {
                RouteApp::Ghost => code.ghost_message(),
                _ => code.plain_message(),
            };
            prop_assert_eq!(error["message"].as_str(), Some(expected_message));
            let expected_fields = if app == RouteApp::Flight { 4 } else { 3 };
            prop_assert_eq!(error.as_object().map(|o| o.len()), Some(expected_fields));
            if app == RouteApp::Flight {
                prop_assert_eq!(error["retryable"].as_bool(), Some(code.retryable()));
            }
            let response = render_envelope(code, code.status(), app, &request_id);
            prop_assert_eq!(response.headers()["content-type"].to_str().ok(), Some("application/json"));
            prop_assert_eq!(response.status(), code.status());
        }

        #[test]
        fn prop_only_two_codes_are_retryable(code in any_code()) {
            let expected = matches!(code, ErrorCode::StorageWriteFailed | ErrorCode::VoiceProviderFailed);
            prop_assert_eq!(code.retryable(), expected);
        }
    }
}