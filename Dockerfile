# Build and test toolchain for SQLiteMCP Studio (Tauri v2 + Rust + Node).
# It is a development image: the app itself is a desktop program and is not run in a container,
# except headlessly under Xvfb for the smoke test (see docker-compose.yml).
FROM rust:1-bookworm

RUN apt-get update && apt-get install -y --no-install-recommends \
    libwebkit2gtk-4.1-dev build-essential curl wget file libxdo-dev libssl-dev \
    libayatana-appindicator3-dev librsvg2-dev pkg-config xvfb \
 && rm -rf /var/lib/apt/lists/*
RUN rustup component add clippy rustfmt && chmod -R a+rX /usr/local/rustup /usr/local/cargo

# Node (same major version as CI), copied from the official image.
COPY --from=node:24-bookworm-slim /usr/local/bin/node /usr/local/bin/node
COPY --from=node:24-bookworm-slim /usr/local/lib/node_modules /usr/local/lib/node_modules
RUN ln -s ../lib/node_modules/npm/bin/npm-cli.js /usr/local/bin/npm \
 && ln -s ../lib/node_modules/npm/bin/npx-cli.js /usr/local/bin/npx

# Mount points for the named volumes in docker-compose.yml, writable by any uid.
RUN mkdir -p /work/node_modules /cargo-home /target && chmod 777 /work /work/node_modules /cargo-home /target

WORKDIR /work
