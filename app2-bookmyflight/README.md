# App 2: BookMyFlight (Transactional Airline Booking & WAL Ledger)
- **Live Route:** `/flight/ui` on `https://skeleton-crew-live.onrender.com`
- **Backend Endpoints:** `POST /flight/book`, `GET /flight/ledger`
- **How It Uses the 6-Pillar Skeleton:** Enforces write-capable Guard signatures, validates passenger/seat/route payloads via the Translator, and persists every booking durably to `wal.log` and `master.dat`.
