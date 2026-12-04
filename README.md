# Switch Server

**Kiroween 2026, Skeleton Crew category.**

One Rust backend (Axum, CQRS, a write-ahead log and an in-memory bus) that runs two unrelated apps from a single reusable skeleton. A request's `X-App-Id` header decides which app answers.

| App | What it is | Where |
|---|---|---|
| **Phantom Peace** | A voice-first gothic story. A little ghost walks you through a haunted road, a castle and a mirror, then a counsel table. A Brain matches what you say against the Bhagavad Gita and answers in short, blunt, healing lines. | `/` |
| **BookMyFlight** | A flight search and booking desk. You can book several passengers on one flight, see a boarding pass for every ticket, and refresh your bookings list. | `/flight/ui` |

A small "Switch App" pill in the top corner of each app links to the other.

## The six pillars

1. **Gateway.** Axum routes each request by its `X-App-Id` header.
2. **Guard.** It checks the HMAC-SHA256 signature of the header, then applies a policy per app. Ghost is read-only. Flight can write.
3. **Translator.** It standardizes input before the Brain sees it. For flights it validates the passenger name, seat, amount, flight number, airports and date.
4. **Brain.** In-memory structures. Ghost uses an integer-only adjacency list. Flight uses a doubly linked list.
5. **Connector.** A custom store with no SQL database: an in-memory range map, an append-only `master.dat` and a write-ahead log (`wal.log`). Each `master.dat` line is `[ID] | [APP] | [DATA]`.
6. **Black Box.** Central logging to `blackbox.log` and a per-app error envelope. Clients never see internal details.

## Run it

You need Rust 1.85 or newer (the crate uses edition 2024).

```powershell
# Windows (PowerShell)
$env:SWITCH_DEMO='1'; cargo run
```

```bash
# macOS and Linux
SWITCH_DEMO=1 cargo run
```

Then open:

- Phantom Peace: <http://localhost:8080/>
- BookMyFlight: <http://localhost:8080/flight/ui>


**Live Demo:**
https://skeleton-crew-live.onrender.com

The server prints two signed tokens (Ghost and Flight) when it starts. Use them in the `X-App-Id` header when you call the API directly.

> **Demo mode.** `SWITCH_DEMO=1` is what lets a browser use the apps, because a browser cannot hold the signing secret. It lets `/ghost?demo=true` answer without a header, and it turns on `/flight/demo-tokens`, which gives any visitor valid signed tokens, including the Flight one that can write bookings. Use it for demos only. Without it, requests need a real `X-App-Id`, and BookMyFlight shows "Online booking is not available right now."

## API

| Route | Method | Identity | What it does |
|---|---|---|---|
| `/ghost` | GET, POST | Ghost (read-only) | Counsel from the Brain |
| `/ghost/voice` | POST | Ghost | Audio in, counsel out |
| `/ghost/read/:id` | GET | Ghost | Read one stored record |
| `/flight` | GET | Flight | Flight app status |
| `/flight/book` | POST | Flight (write) | Validate, then write a booking |
| `/flight/ledger` | GET | Flight | The newest bookings and the total |
| `/flight/demo-tokens` | GET | none | Demo mode only; 404 otherwise |
| `/flight/ui` | GET | none | The BookMyFlight page |

Example booking:

```json
POST /flight/book
{ "passenger_name": "Asha Rao", "seat": "14A", "amount": 129,
  "flight_number": "BM402", "origin": "DEL", "destination": "BOM", "date": "2026-12-10" }
```

The flight fields are optional. If you send any one of them you must send all four. A request with only name, seat and amount is still accepted. An invalid booking returns `422 BOOKING_INVALID` and writes nothing.

## Tests

```powershell
cargo test    # 242 unit and 7 integration tests
```

The browser tests drive headless Chrome against a running demo server on port 8080:

```powershell
powershell -NoProfile -File scripts\selftest.ps1 -UseRunningServer
powershell -NoProfile -File scripts\walkthrough.ps1 -UseRunningServer
powershell -NoProfile -File scripts\flight_walkthrough.ps1   # starts its own server; port 8080 must be free
```

## Deploy on Render (Docker)

The `Dockerfile` is a two-stage build. It sets `CARGO_BUILD_JOBS=1` so the compile fits in 512 MB of RAM, and it runs the server as an unprivileged user.

- The server listens on `0.0.0.0:$PORT`, and on 8080 if `PORT` is not set. Render sets `PORT` for you.
- Set `SWITCH_DEMO=1` in Render's environment if you want the public demo to work. Read the demo-mode warning above first.
- The free tier has no persistent disk, so `master.dat`, `wal.log` and `blackbox.log` are lost on each deploy or restart.
- The signing key is currently a constant in `src/app_id.rs`. Move it to an environment variable before you rely on the Guard for anything real.

## Repository layout

| Path | Contents |
|---|---|
| `src/` | The Rust server. Shared skeleton: `main.rs`, `bus.rs`, `cqrs_storage.rs`, `io_backend.rs`, `app_id.rs`, `error.rs`, `blackbox/`, and the storage and WAL modules. Ghost: `ghost_*.rs`. Flight: `flight_*.rs`. |
| `public/` | The frontend the server actually serves: Phantom Peace at `/` and BookMyFlight at `/flight/ui`. Pictures and sounds are in `public/assets/`, with their own README. |
| `app1-phantom-peace/`, `app2-bookmyflight/` | Standalone copies of each app's frontend, each with its own README. The server does not serve these. If you edit one, edit `public/` too. |
| `ghost_dataset.json` | The verses the Ghost Brain loads at startup. |
| `scripts/` | The browser test scripts above. |
| `tests/` | Integration tests. |
| `.kiro/` | The Kiro specs, steering and hooks used to build the project. |
| `Dockerfile` | The production image for Render. |


## Rules the code follows

- No external database. Storage is the custom engine only.
- Locks come from `parking_lot`, not `std::sync`.
- Bad input never panics. Functions return `Result`.
- The request path stays inside the Rust process.
