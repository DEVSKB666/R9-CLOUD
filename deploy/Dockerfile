# syntax=docker/dockerfile:1.7
# cargo-chef splits the build: third-party crates compile in their own layer,
# which the registry/GHA layer cache keeps until Cargo.lock changes, so a code
# change only rebuilds our own crates. (A RUN cache mount is not kept between
# GitHub runners, which is why every CI build used to start from scratch.)
FROM lukemathwalker/cargo-chef:latest-rust-1-bookworm AS chef
WORKDIR /build
RUN apt-get update && apt-get install -y --no-install-recommends clang cmake pkg-config libssl-dev && rm -rf /var/lib/apt/lists/*

FROM chef AS planner
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY src-tauri ./src-tauri
RUN cargo chef prepare --recipe-path recipe.json

FROM chef AS builder
# CI builds with all cores; on the shared VPS keep the default of 2 jobs.
ARG CARGO_JOBS=2
COPY --from=planner /build/recipe.json recipe.json
RUN cargo chef cook --release --locked -p r9-cloud-server -j ${CARGO_JOBS} --recipe-path recipe.json
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY src-tauri ./src-tauri
# Declared after the dependency layer: a new commit must not invalidate it.
ARG R9_GIT_SHA=dev
ENV R9_GIT_SHA=$R9_GIT_SHA
RUN cargo build --release --locked -p r9-cloud-server -j ${CARGO_JOBS} && cp target/release/r9-cloud-server /r9-cloud-server

FROM debian:bookworm-slim
# flac: reference libFLAC encoder for lossless instant previews (streams, low memory).
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates libssl3 libstdc++6 flac libarchive-tools && rm -rf /var/lib/apt/lists/* && useradd -m -u 10001 r9cloud && mkdir /data && chown r9cloud /data
COPY --from=builder /r9-cloud-server /usr/local/bin/r9-cloud-server
RUN ln -s /usr/local/bin/r9-cloud-server /usr/local/bin/samplevault-server
USER r9cloud
WORKDIR /data
ENV CLOUD_DATA_DIR=/data/cloud BIND_ADDR=0.0.0.0:8787
ENTRYPOINT ["r9-cloud-server"]
