# syntax=docker/dockerfile:1

# ---------- Builder ----------
# Bookworm on both stages keeps the glibc versions identical. Rust 1.85+ is
# required (Cargo.toml uses edition 2024); the "1" tag tracks the latest 1.x.
FROM rust:1-slim-bookworm AS builder

# One compiler job at a time keeps peak memory under Render's 512 MB free tier.
ENV CARGO_BUILD_JOBS=1
WORKDIR /build

# Build the dependencies first, against an empty main, so this layer is cached
# until Cargo.toml or Cargo.lock change.
COPY Cargo.toml Cargo.lock ./
RUN mkdir src \
    && echo "fn main() {}" > src/main.rs \
    && cargo build --release \
    && rm -rf src target/release/switch_server target/release/deps/switch_server*

COPY src ./src
RUN cargo build --release

# ---------- Runtime ----------
FROM debian:bookworm-slim

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --create-home --home-dir /app --shell /usr/sbin/nologin switch

WORKDIR /app
COPY --from=builder /build/target/release/switch_server /app/switch_server
COPY public /app/public
COPY ghost_dataset.json /app/ghost_dataset.json
# The server writes master.dat, wal.log, snapshot.bin and blackbox.log into its
# working directory, so that directory belongs to the unprivileged user.
RUN chown -R switch:switch /app
USER switch

# The server listens on 0.0.0.0:$PORT (8080 when PORT is unset). Render sets PORT.
EXPOSE 8080
CMD ["/app/switch_server"]
