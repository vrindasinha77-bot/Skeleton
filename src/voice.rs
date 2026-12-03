//! Pillar 3: The Translator (Intake) - voice side.
//!
//! `VoiceEngine` converts audio to text before it reaches the Brain, and text
//! back to audio for the reply. Real providers (a cloud STT/TTS API) implement
//! the same trait later; `MockVoiceEngine` lets the whole pipeline run and be
//! tested without an API key.

use async_trait::async_trait;
use std::fmt;

/// Failures from a voice engine. Handlers map these to HTTP statuses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VoiceError {
    /// The uploaded audio had zero bytes.
    EmptyAudio,
    /// The audio could not be decoded by this engine.
    UnsupportedAudio,
    /// Text to synthesize was empty or whitespace.
    EmptyText,
    /// The upstream provider failed (network error, quota, bad response).
    #[allow(dead_code)] // Constructed by real providers; the mock never fails this way.
    Provider(String),
}

impl fmt::Display for VoiceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VoiceError::EmptyAudio => write!(f, "audio is empty"),
            VoiceError::UnsupportedAudio => write!(f, "audio format is not supported"),
            VoiceError::EmptyText => write!(f, "text to synthesize is empty"),
            VoiceError::Provider(msg) => write!(f, "voice provider error: {}", msg),
        }
    }
}

impl std::error::Error for VoiceError {}

/// Speech-to-text and text-to-speech behind one swappable interface.
///
/// Implementations must be `Send + Sync` so one instance can sit in `AppState`
/// as `Arc<dyn VoiceEngine>` and serve concurrent requests.
#[async_trait]
pub trait VoiceEngine: Send + Sync {
    /// Transcribe `audio_bytes` into text.
    async fn speech_to_text(&self, audio_bytes: Vec<u8>) -> Result<String, VoiceError>;

    /// Synthesize `text` into audio bytes.
    #[allow(dead_code)] // Not wired to an endpoint yet; /ghost/voice returns text.
    async fn text_to_speech(&self, text: &str) -> Result<Vec<u8>, VoiceError>;
}

/// Offline engine for development and tests.
///
/// - Default mode treats the uploaded bytes as a UTF-8 transcript, so
///   `curl --data-binary "I feel lost" ...` behaves like a spoken sentence.
///   Bytes that are not valid UTF-8 return `VoiceError::UnsupportedAudio`.
/// - `with_transcript` always returns a fixed transcript for any non-empty audio.
/// - `text_to_speech` returns the UTF-8 bytes of the text as stand-in audio.
#[derive(Debug, Clone, Default)]
pub struct MockVoiceEngine {
    fixed_transcript: Option<String>,
}

impl MockVoiceEngine {
    pub fn new() -> Self {
        Self::default()
    }

    #[allow(dead_code)] // Used by tests; handy for demos without a real microphone.
    pub fn with_transcript(transcript: impl Into<String>) -> Self {
        Self { fixed_transcript: Some(transcript.into()) }
    }
}

#[async_trait]
impl VoiceEngine for MockVoiceEngine {
    async fn speech_to_text(&self, audio_bytes: Vec<u8>) -> Result<String, VoiceError> {
        if audio_bytes.is_empty() {
            return Err(VoiceError::EmptyAudio);
        }
        if let Some(fixed) = &self.fixed_transcript {
            return Ok(fixed.clone());
        }
        String::from_utf8(audio_bytes).map_err(|_| VoiceError::UnsupportedAudio)
    }

    async fn text_to_speech(&self, text: &str) -> Result<Vec<u8>, VoiceError> {
        if text.trim().is_empty() {
            return Err(VoiceError::EmptyText);
        }
        Ok(text.as_bytes().to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[tokio::test]
    async fn stt_passes_utf8_bytes_through_as_transcript() {
        let engine = MockVoiceEngine::new();
        let text = engine.speech_to_text(b"I feel lost".to_vec()).await.unwrap();
        assert_eq!(text, "I feel lost");
    }

    #[tokio::test]
    async fn stt_rejects_empty_audio() {
        let engine = MockVoiceEngine::new();
        assert_eq!(engine.speech_to_text(Vec::new()).await, Err(VoiceError::EmptyAudio));
    }

    #[tokio::test]
    async fn stt_rejects_non_utf8_audio() {
        let engine = MockVoiceEngine::new();
        let result = engine.speech_to_text(vec![0xFF, 0xFE, 0xFD]).await;
        assert_eq!(result, Err(VoiceError::UnsupportedAudio));
    }

    #[tokio::test]
    async fn stt_with_fixed_transcript_ignores_audio_content() {
        let engine = MockVoiceEngine::with_transcript("duty and action");
        let text = engine.speech_to_text(vec![0xFF, 0x00, 0x01]).await.unwrap();
        assert_eq!(text, "duty and action");
    }

    #[tokio::test]
    async fn stt_with_fixed_transcript_still_rejects_empty_audio() {
        let engine = MockVoiceEngine::with_transcript("anything");
        assert_eq!(engine.speech_to_text(Vec::new()).await, Err(VoiceError::EmptyAudio));
    }

    #[tokio::test]
    async fn tts_returns_non_empty_audio() {
        let engine = MockVoiceEngine::new();
        let audio = engine.text_to_speech("Be steady.").await.unwrap();
        assert!(!audio.is_empty());
    }

    #[tokio::test]
    async fn tts_rejects_blank_text() {
        let engine = MockVoiceEngine::new();
        assert_eq!(engine.text_to_speech("   ").await, Err(VoiceError::EmptyText));
    }

    #[tokio::test]
    async fn engine_works_as_shared_trait_object() {
        let engine: Arc<dyn VoiceEngine> = Arc::new(MockVoiceEngine::new());
        let clone = engine.clone();
        let handle = tokio::spawn(async move { clone.speech_to_text(b"hello".to_vec()).await });
        assert_eq!(handle.await.unwrap().unwrap(), "hello");
        assert!(engine.text_to_speech("hi").await.is_ok());
    }

    #[test]
    fn error_display_messages_are_non_empty() {
        let errors = [
            VoiceError::EmptyAudio,
            VoiceError::UnsupportedAudio,
            VoiceError::EmptyText,
            VoiceError::Provider("quota".into()),
        ];
        for e in errors {
            assert!(!e.to_string().is_empty());
        }
    }
}
