# Switch Server: System Architecture & Rules


## Core Concept
A unified, high-speed Rust backend engine that powers multiple distinct applications simultaneously using header-based routing, avoiding AI-generated code churn and core-drift. 
Currently powers two apps:
1. **Ghost Counselor**: An eerie but healing AI that uses psychology and sacred scriptures (like the Bhagavad Gita). Outputs rude/short text but healing in essence. Requires audio-to-text intake.
2. **Flight Booking**: A transactional engine handling real-time reservations and ledger writes.

## The 6 Essential Pillars
1. **The Gateway (Routing)**: Axum web server routing requests based on the `X-App-Id` header.
2. **The Guard (Security)**: HMAC-SHA256 signature verification of the `X-App-Id` header. Policy Registry (Ghost = read-only, Flight = write permission).
3. **The Translator (Intake)**: Standardizing incoming text and audio before hitting the Brain.
4. **The Brain (Business Logic)**: In-memory data structures. Ghost uses an Integer-Only Adjacency List (Graph). Flight uses a Dynamic Linked List.
5. **The Connector (Storage)**: Custom hybrid storage. In-memory Range Map, append-only Master File (`master.dat`), and Write-Ahead Logging (`wal.log`). NO external SQL databases.
6. **The Black Box Recorder (Logging)**: Graceful error handling, centralized logging, and per-app error envelopes.

## Tech Stack & Engineering Rules
- **Language**: Rust (Edition 2024). 
- **Web Framework**: Axum 0.7 with Tokio async runtime.
- **Concurrency**: Use `parking_lot` for RwLock/Mutex (no standard library std::sync locks).
- **Security**: `hmac`, `sha2`, and `hex` crates for signature verification.
- **Serialization**: `serde_json` for HTTP responses. Custom binary formats for WAL/Snapshots.
- **Error Handling**: Never panic on malformed input or external failures. Always return `Result<T, E>`.
- **Code Structure**: Keep files small and modular. Do not create massive monolith files.

## Critical Invariants (DO NOT BREAK THESE)
- The storage engine must NEVER use a standard database. It is custom-built.
- The `master.dat` file uses the exact format: `[ID] | [APP] | [DATA]\n`.
- The hot path (user requests) must stay in the Rust process. Redis is only used for cross-server coordination.