# syntax=docker/dockerfile:1.7
FROM rust:1-bookworm AS builder
WORKDIR /build
RUN apt-get update && apt-get install -y --no-install-recommends clang cmake pkg-config libssl-dev && rm -rf /var/lib/apt/lists/*
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY src-tauri ./src-tauri
# CI builds with all cores; on the shared VPS keep the default of 2 jobs.
ARG CARGO_JOBS=2
ARG R9_GIT_SHA=dev
ENV R9_GIT_SHA=$R9_GIT_SHA
RUN --mount=type=cache,target=/usr/local/cargo/registry --mount=type=cache,target=/build/target,sharing=locked \
    cargo build --release --locked -p samplevault-server -j ${CARGO_JOBS} && cp target/release/samplevault-server /samplevault-server
FROM debian:bookworm-slim
# flac: reference libFLAC encoder for lossless instant previews (streams, low memory).
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates libssl3 libstdc++6 flac && rm -rf /var/lib/apt/lists/* && useradd -m -u 10001 samplevault && mkdir /data && chown samplevault /data
COPY --from=builder /samplevault-server /usr/local/bin/samplevault-server
USER samplevault
WORKDIR /data
ENV CLOUD_DATA_DIR=/data/cloud BIND_ADDR=0.0.0.0:8787
ENTRYPOINT ["samplevault-server"]
