# The one environment SQLiteMCP Studio is built, tested and run in (image name: sqlitemcp-dev).
#
# It holds only tools, no project code: Rust, cargo-deb, the X11/OpenGL libraries the native
# window loads at run time (with Mesa's software renderer), and Xvfb for headless tests. The
# repository is bind-mounted at /work by docker-compose.yml, so you rebuild the image only when
# this file changes (`make image`).
FROM rust:1-bookworm

RUN apt-get update && apt-get install -y --no-install-recommends \
    pkg-config python3 curl xvfb \
    libx11-6 libxcursor1 libxrandr2 libxi6 libxkbcommon0 libxkbcommon-x11-0 \
    libgl1 libegl1 libgl1-mesa-dri libwayland-client0 libwayland-egl1 \
 && rm -rf /var/lib/apt/lists/*
RUN rustup component add clippy rustfmt \
 && cargo install cargo-deb --locked --root /usr/local \
 && rm -rf /usr/local/cargo/registry \
 && chmod -R a+rX /usr/local/rustup /usr/local/cargo

# Mount points for the named volumes in docker-compose.yml, writable by any uid.
# /appdata holds the app's own data (MCP token, remembered databases, UI preferences).
RUN mkdir -p /cargo-home /target /appdata /work \
 && chmod 777 /cargo-home /target /appdata /work

WORKDIR /work
