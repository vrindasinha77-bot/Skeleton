mod app_id;
mod blackbox;
mod bus;
mod cqrs_storage;
mod error;
mod handlers;
mod reader_index;
mod storage;
mod subscriber;
mod wal_error;
mod wal_entry;
mod wal_reader;
mod wal_writer;
mod io_backend;
mod range_map;
mod voice;

mod ghost_brain;
mod ghost_counsel;
mod ghost_counsel_themes;
mod ghost_tags;
mod flight_brain;
mod flight_handlers;
mod flight_translator;

#[cfg(test)]
mod test_helpers;
#[cfg(test)]
mod handler_tests;
#[cfg(test)]
mod blackbox_http_tests;
#[cfg(test)]
mod static_tests;
#[cfg(test)]
mod demo_tests;
#[cfg(test)]
mod flight_tests;

use axum::{extract::DefaultBodyLimit, routing::{get, get_service, post}, Router};
use std::io::Write;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use parking_lot::Mutex;
use tower_http::services::{ServeDir, ServeFile};
use storage::StorageEngine;
use bus::{InMemoryBus, RangeUpdateBus};
use reader_index::ReaderIndex;
pub use subscriber::seed_reader_index;
use cqrs_storage::{CommandStorage, QueryStorage};

use flight_brain::FlightBrain;
use ghost_brain::GhostBrain;

#[derive(Clone)]
pub struct AppState {
    pub cmd_storage: CommandStorage,
    pub query_storage: QueryStorage,
    pub bus: Arc<dyn RangeUpdateBus>,
    pub reader_index: Arc<ReaderIndex>,
    pub ghost_brain: Arc<GhostBrain>,
    pub voice: Arc<dyn voice::VoiceEngine>,
    pub flight_brain: Arc<FlightBrain>,
    /// `/ghost?demo=true` works without `X-App-Id` (`SWITCH_DEMO=1`). Off by default.
    pub demo_mode: bool,
}

/// Directory holding master.dat, wal.log, snapshot.bin and blackbox.log.
const DATA_DIR: &str = ".";

/// Directory served at `/` (the story frontend), relative to the working directory.
const PUBLIC_DIR: &str = "public";

/// Largest audio upload accepted by `/ghost/voice` (10 MiB).
const MAX_AUDIO_BYTES: usize = 10 * 1024 * 1024;

/// Port used when `PORT` is unset or not a valid port number.
const DEFAULT_PORT: u16 = 8080;

/// The port to listen on, from the `PORT` environment variable that hosts such as
/// Render set. A missing value gives 8080; an unusable one is logged and gives 8080.
fn port_from(raw: Option<&str>) -> u16 {
    match raw.map(str::trim) {
        None | Some("") => DEFAULT_PORT,
        Some(text) => match text.parse::<u16>() {
            Ok(port) if port != 0 => port,
            _ => {
                log::warn!("PORT '{}' is not a valid port number; using {}", text, DEFAULT_PORT);
                DEFAULT_PORT
            }
        },
    }
}

/// The route table with the frontend served from `public_dir`. API routes are
/// matched first; any other path is looked up in `public_dir`, so `/` serves
/// `index.html`. ServeDir rejects paths that would leave `public_dir`.
pub fn routes_with_public(state: AppState, public_dir: &Path) -> Router {
    Router::new()
        .route("/ghost", post(handlers::ghost_handler).get(handlers::ghost_handler))
        .route("/flight", get(handlers::flight_handler))
        .route("/flight/book", post(handlers::flight_book_handler))
        .route("/flight/ledger", get(flight_handlers::flight_ledger_handler))
        .route("/flight/demo-tokens", get(flight_handlers::flight_demo_tokens_handler))
        // The BookMyFlight page. It is a static file, so no identity is needed to load it.
        .route_service("/flight/ui", get_service(ServeFile::new(public_dir.join("flight.html"))))
        .route("/ghost/read/:id", get(handlers::ghost_read_handler))
        .route(
            "/ghost/voice",
            post(handlers::ghost_voice_handler).layer(DefaultBodyLimit::max(MAX_AUDIO_BYTES)),
        )
        .with_state(state)
        .fallback_service(ServeDir::new(public_dir))
}

/// The base route table using the default public directory.
pub fn routes(state: AppState) -> Router {
    routes_with_public(state, std::path::Path::new(PUBLIC_DIR))
}

/// The server's router: every route wrapped in the Black Box layer.
pub fn build_router(state: AppState) -> Router {
    blackbox::with_blackbox(routes(state))
}


/// Demo mode lets `/ghost?demo=true` and `/ghost/voice?demo=true` skip the
/// Guard so the browser demo can reach the Ghost Brain. It is off unless `SWITCH_DEMO` is `1` or `true`.
fn demo_mode_from_env() -> bool {
    let on = matches!(std::env::var("SWITCH_DEMO").as_deref(), Ok("1") | Ok("true"));
    if on {
        log::warn!("DEMO MODE: /ghost?demo=true and /ghost/voice?demo=true answer without X-App-Id, and /flight/demo-tokens hands the identity tokens to the browser. Do not enable this in production.");
    }
    on
}

/// Logs a startup failure and exits with status 1.
fn fatal(message: std::fmt::Arguments) -> ! {
    log::error!("{}", message);
    blackbox::flush();
    std::process::exit(1)
}

/// Prints the identity tokens to stdout only. They never pass through the
/// logger, so they never reach blackbox.log.
fn print_token_banner(addr: SocketAddr) {
    let token = |app: &str| app_id::generate_signature(app).unwrap_or_else(|| "<unavailable>".into());
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "Switch Server listening on http://{}", addr);
    let _ = writeln!(out, "--- COPY YOUR SECURE TOKENS ---");
    let _ = writeln!(out, "Ghost:  {}", token("ghost"));
    let _ = writeln!(out, "Flight: {}", token("flight"));
    let _ = writeln!(out, "-------------------------------");
    let _ = out.flush();
}

#[tokio::main]
async fn main() {
    // 1. The Black Box Recorder comes first, so every later failure is recorded.
    blackbox::init(blackbox::LoggerConfig::from_env(DATA_DIR));
    blackbox::panic_hook::install();

    // 2. Storage engine (WAL protected). `new` takes the data directory and
    // creates master.dat inside it; it also logs the recovery summary.
    let engine = match StorageEngine::new(std::path::Path::new(DATA_DIR)) {
        Ok(engine) => engine,
        Err(e) => fatal(format_args!("storage engine failed to start in '{}': {}", DATA_DIR, e)),
    };
    let engine_arc = Arc::new(Mutex::new(engine));

    // 3. CQRS views
    let cmd_storage = CommandStorage::new(engine_arc.clone());
    let query_storage = QueryStorage::new(engine_arc.clone());

    // 4. Bus and Ghost reader index, seeded from storage before any request.
    let bus: Arc<dyn RangeUpdateBus> = Arc::new(InMemoryBus::new(100));
    let reader_index = ReaderIndex::new();
    seed_reader_index(&query_storage, &reader_index);

    // 5. Ghost Brain from the dataset
    let ghost_brain = match GhostBrain::load_ghost_dataset("ghost_dataset.json") {
        Ok(brain) => {
            log::info!("ghost brain: loaded {} verses from ghost_dataset.json", brain.len());
            Arc::new(brain)
        }
        Err(e) => {
            log::warn!("ghost brain: could not load ghost_dataset.json ({}); starting empty", e);
            Arc::new(GhostBrain::new())
        }
    };

    // 6. Ghost subscriber keeps the reader index in sync from here on.
    subscriber::spawn_subscriber(bus.clone(), reader_index.clone(), query_storage.clone());

    let state = AppState {
        cmd_storage,
        query_storage,
        bus,
        reader_index,
        ghost_brain,
        // Swap for a real provider here once an API key is available.
        voice: Arc::new(voice::MockVoiceEngine::new()),
        flight_brain: Arc::new(FlightBrain::new()),
        demo_mode: demo_mode_from_env(),
    };
    if !Path::new(PUBLIC_DIR).is_dir() {
        log::warn!(
            "frontend directory '{}' not found; the API still works but static files will return 404",
            PUBLIC_DIR
        );
    }
    let app = build_router(state);

    // 7. Listen. A busy port is a logged error and exit 1, not a panic.
    // Read PORT from Render, default to 8080
    let port = std::env::var("PORT")
        .unwrap_or_else(|_| "8080".to_string())
        .parse::<u16>()
        .unwrap_or(8080);
    
    // Bind to 0.0.0.0 for Render
    let addr = SocketAddr::from(([0, 0, 0, 0], port));

    // --- Replace the OLD `let addr = ...` line with the above ---

    let listener = match tokio::net::TcpListener::bind(addr).await {
        Ok(l) => l,
        Err(e) => fatal(format_args!("cannot listen on {}: {}", addr, e)),
    };
    log::info!("switch server listening on http://{}", addr);
    print_token_banner(addr);

    if let Err(e) = axum::serve(listener, app).await {
        fatal(format_args!("server stopped: {}", e));
    }

}

#[cfg(test)]
mod listen_tests {
    use super::*;

    #[test]
    fn binds_all_interfaces_on_8080_when_port_is_unset() {
        let addr = listen_addr(None);
        assert_eq!(addr.ip().to_string(), "0.0.0.0");
        assert_eq!(addr.port(), 8080);
    }

    #[test]
    fn reads_the_port_from_the_environment_value() {
        assert_eq!(listen_addr(Some("10000")).port(), 10000);
        assert_eq!(listen_addr(Some(" 3000 ")).port(), 3000);
    }

    #[test]
    fn unusable_ports_fall_back_to_8080() {
        for bad in ["", "abc", "0", "70000", "-1", "80 80"] {
            assert_eq!(listen_addr(Some(bad)).port(), 8080, "{bad:?}");
        }
    }
}
