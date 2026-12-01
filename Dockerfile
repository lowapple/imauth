# Multi-stage build for imauth

# Stage 1: Build
FROM rust:1.88-slim AS builder

RUN apt-get update && apt-get install -y --no-install-recommends \
    protobuf-compiler \
    pkg-config \
    libssl-dev \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /build

# Copy workspace files
COPY .cargo/config.toml ./.cargo/config.toml
COPY Cargo.toml Cargo.lock ./
COPY patches/ ./patches/
COPY crates/ ./crates/
COPY proto/ ./proto/
COPY scripts/provider-record.mjs scripts/provider-record-redaction.mjs ./scripts/

# Build release binaries
RUN cargo build --release -p imauth-server -p imauth-cli

# Bitwarden CLI and its Node runtime, built for the target architecture.
FROM node:22-bookworm-slim AS bitwarden-cli
ARG BITWARDEN_CLI_VERSION=2026.11.1
RUN apt-get update && apt-get install -y --no-install-recommends python3 make g++ \
    && npm install --global --prefix /opt/bitwarden "@bitwarden/cli@${BITWARDEN_CLI_VERSION}" \
    && /opt/bitwarden/bin/bw --version

# Runtime
FROM debian:bookworm-slim

RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates \
    libssl3 \
    && rm -rf /var/lib/apt/lists/*

# Create imauth user
RUN useradd -m -s /bin/sh imauth

# Copy binaries
COPY --from=bitwarden-cli /usr/local/bin/node /usr/local/bin/node
COPY --from=bitwarden-cli /opt/bitwarden/ /opt/bitwarden/
ENV PATH="/opt/bitwarden/bin:${PATH}"
COPY --from=builder /build/target/release/imauth-server /usr/local/bin/imauth-server
COPY --from=builder /build/target/release/imauth /usr/local/bin/imauth

# Data directory
RUN mkdir -p /data/.imauth && chown -R imauth:imauth /data && chmod 700 /data
ENV HOME=/data

USER imauth

EXPOSE 50051

ENTRYPOINT ["/usr/local/bin/imauth-server"]
CMD ["serve"]
