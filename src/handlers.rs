use crate::app_id::{AppId, GhostReader};
use crate::bus::BusEvent;
use crate::error::{AppError, ErrorCode};
use crate::flight_brain::TransactionRecord;
use crate::flight_translator::{self, RawBooking};
use crate::ghost_counsel::{self, Counsel};
use crate::AppState;
use axum::{body::Bytes, extract::{Path, State}, Json};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize)]
pub struct BookingRequest {
    pub passenger_name: String,
    pub seat: String,
    /// Fare for the ledger. Optional so existing clients keep working.
    #[serde(default)]
    pub amount: f64,
    /// Flight details. All four together switch on the Translator's strict
    /// rules; none of them is the old request shape, accepted as before.
    #[serde(default)]
    pub flight_number: Option<String>,
    #[serde(default)]
    pub origin: Option<String>,
    #[serde(default)]
    pub destination: Option<String>,
    #[serde(default)]
    pub date: Option<String>,
}

#[derive(Deserialize)]
pub struct GhostQueryRequest {
    pub query: Option<String>,
    pub text: Option<String>,
}

pub async fn ghost_handler(
    reader: GhostReader,
    State(state): State<AppState>,
    query_params: Option<axum::extract::Query<std::collections::HashMap<String, String>>>,
    body: Option<Json<GhostQueryRequest>>,
) -> Result<Json<Value>, AppError> {
    let policy = reader.get_policy();

    let mut query_text = None;
    if let Some(Json(req)) = body {
        query_text = req.query.or(req.text);
    }
    if query_text.is_none() {
        if let Some(axum::extract::Query(params)) = query_params {
            query_text = params.get("query").cloned().or_else(|| params.get("text").cloned());
        }
    }

    if let Some(text) = query_text {
        return match ghost_counsel::counsel(&state.ghost_brain, &text) {
            Some(counsel) => Ok(Json(counsel_body(&counsel, policy.write_permission, None))),
            // Only the length is logged: the query text is user content.
            None => Err(AppError::new(
                ErrorCode::VerseNotFound,
                format!("no verse loaded for the problem (query_chars={})", text.chars().count()),
            )),
        };
    }

    Ok(Json(json!({
        "app": "ghost",
        "write_access": policy.write_permission,
        "message": "The ghost stirs. Send a JSON body or query param 'query' or 'text' to receive a healing message from the Bhagavad Gita."
    })))
}

pub async fn flight_handler(
    app_id: AppId,
    State(_state): State<AppState>,
) -> Result<Json<Value>, AppError> {
    let policy = app_id.get_policy();
    if !policy.write_permission {
        return Err(AppError::new(ErrorCode::WriteForbidden, "policy denies writes for this app"));
    }
    Ok(Json(json!({
        "app": "flight",
        "write_access": policy.write_permission,
        "message": "Runway clear. Ledger write access granted."
    })))
}

pub async fn flight_book_handler(
    app_id: AppId,
    State(state): State<AppState>,
    Json(payload): Json<BookingRequest>,
) -> Result<Json<Value>, AppError> {
    let policy = app_id.get_policy();
    if !policy.write_permission {
        return Err(AppError::new(ErrorCode::WriteForbidden, "policy denies writes for this app"));
    }

    // 1. The Translator validates and standardizes the booking before anything
    // is written. A rejected booking never reaches the WAL or the Brain.
    let booking = flight_translator::translate(
        &RawBooking {
            passenger_name: &payload.passenger_name,
            seat: &payload.seat,
            amount: payload.amount,
            flight_number: payload.flight_number.as_deref(),
            origin: payload.origin.as_deref(),
            destination: payload.destination.as_deref(),
            date: payload.date.as_deref(),
        },
        flight_translator::today_utc(),
    )?;
    let data = booking.ledger_line();

    // 2. Write through the WAL. A failure becomes a 500 STORAGE_WRITE_FAILED
    // envelope; nothing is recorded or published.
    let outcome = state.cmd_storage.append("flight", &data)?;
    let seq = outcome.seq;

    // 3. Read it back for the response. The write is already durable, so a
    // failed read-back is reported as null, not as an empty record.
    let record = state.cmd_storage.read(seq);
    if record.is_none() {
        log::warn!("flight booking seq={}: committed but read-back failed; returning raw_file_data=null", seq);
    }

    // 4. Log the committed transaction into the Flight Brain's linked list.
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    state.flight_brain.push_back(TransactionRecord {
        tx_id: seq,
        amount: booking.amount,
        timestamp,
        payload: data,
    });

    // 5. Tell the Ghost side where the record is, using the real offset and length.
    let event = BusEvent::RangeUpdate { seq, offset: outcome.offset, length: outcome.length };
    if let Err(e) = state.bus.publish(event) {
        log::warn!(
            "flight booking seq={}: bus publish failed ({:?}); the ghost index misses this record until restart",
            seq,
            e
        );
    }
    log::debug!("flight booking seq={} committed at offset={} length={}", seq, outcome.offset, outcome.length);

    let details = booking.details.as_ref();
    Ok(Json(json!({
        "status": "success",
        "record_id": seq,
        "raw_file_data": record,
        // Added proof: the booking as the Translator standardized it, where the
        // record landed in master.dat, and the Brain's length after the push.
        "booking": {
            "passenger_name": booking.passenger_name,
            "seat": booking.seat,
            "amount": booking.amount,
            "flight_number": details.map(|d| d.flight_number.as_str()),
            "origin": details.map(|d| d.origin.as_str()),
            "destination": details.map(|d| d.destination.as_str()),
            "date": details.map(|d| d.date.as_str()),
        },
        "storage": { "offset": outcome.offset, "length": outcome.length },
        "brain": { "length": state.flight_brain.len() },
    })))
}

pub async fn ghost_read_handler(
    _app_id: AppId,
    State(state): State<AppState>,
    Path(id): Path<u64>,
) -> Result<Json<Value>, AppError> {
    // 1. Check the ReaderIndex (Ghost's synced map)
    if state.reader_index.get(id).is_none() {
        log::info!("ghost read seq={}: not in reader index (unknown id or not yet synced)", id);
        return Err(AppError::new(ErrorCode::RecordNotFound, format!("seq {} not in reader index", id)));
    }

    // 2. Use QueryStorage to read from the master file
    match state.query_storage.read(id) {
        Some(record) => Ok(Json(json!({
            "status": "success",
            "record_id": id,
            "data": record
        }))),
        None => Err(AppError::new(
            ErrorCode::RecordNotFound,
            format!("seq {} is indexed but storage has no readable record", id),
        )),
    }
}

/// `POST /ghost/voice`: the raw request body is the audio upload.
///
/// Pipeline: audio -> `VoiceEngine::speech_to_text` -> `GhostBrain` -> JSON reply.
/// Only sizes are logged, never the audio or the transcript.
pub async fn ghost_voice_handler(
    reader: GhostReader,
    State(state): State<AppState>,
    audio: Bytes,
) -> Result<Json<Value>, AppError> {
    let policy = reader.get_policy();
    log::debug!("ghost voice: audio_bytes={}", audio.len());

    let transcript = state.voice.speech_to_text(audio.to_vec()).await?;
    let transcript = transcript.trim().to_string();
    if transcript.is_empty() {
        return Err(AppError::new(ErrorCode::NoSpeech, "transcript is blank"));
    }
    let transcript_chars = transcript.chars().count();
    log::debug!("ghost voice: transcript_chars={}", transcript_chars);

    match ghost_counsel::counsel(&state.ghost_brain, &transcript) {
        Some(counsel) => Ok(Json(counsel_body(&counsel, policy.write_permission, Some(&transcript)))),
        None => Err(AppError::new(
            ErrorCode::VerseNotFound,
            format!("no verse loaded for the problem (transcript_chars={})", transcript_chars),
        )),
    }
}

/// The JSON reply for a consolation. `healing_message` is the whole passage in
/// speaking order; the parts are also returned separately for display.
fn counsel_body(counsel: &Counsel, write_access: bool, transcript: Option<&str>) -> Value {
    let mut body = json!({
        "app": "ghost",
        "write_access": write_access,
        "theme": counsel.theme,
        "safety": counsel.safety,
        "pain": counsel.pain,
        "tags": counsel.tags,
        "matched_tags": counsel.matched_tags,
        "empathy": counsel.empathy,
        "krishna_intro": counsel.krishna_intro,
        "verse_id": counsel.verse_id,
        "chapter": counsel.chapter,
        "verse": counsel.verse,
        "verse_text": counsel.verse_text,
        "meaning": counsel.meaning,
        "application": counsel.application,
        "conclusion": counsel.conclusion,
        "chant": counsel.chant,
        "healing_message": counsel.spoken(),
    });
    if let Some(transcript) = transcript {
        body["transcript"] = json!(transcript);
    }
    body
}