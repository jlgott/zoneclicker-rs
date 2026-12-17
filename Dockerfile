FROM rust:latest

RUN apt-get update \
    && apt-get install -y --no-install-recommends mingw-w64 \
    && rm -rf /var/lib/apt/lists/*
RUN rustup target add x86_64-pc-windows-gnu \
    && rustup component add rustfmt clippy

WORKDIR /app

# Fetch crates first so they are cached until Cargo.toml or Cargo.lock change.
COPY Cargo.toml Cargo.lock ./
RUN mkdir src && touch src/lib.rs \
    && cargo fetch --locked --target x86_64-pc-windows-gnu \
    && rm -rf src

COPY src ./src

RUN cargo fmt --check
RUN cargo clippy --target x86_64-pc-windows-gnu --release -- -D warnings
RUN cargo test --lib
RUN cargo build --release --target x86_64-pc-windows-gnu
