FROM rust:1-bookworm AS builder
WORKDIR /build
RUN apt-get update && apt-get install -y --no-install-recommends clang cmake pkg-config libssl-dev && rm -rf /var/lib/apt/lists/*
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY src-tauri ./src-tauri
RUN cargo build --release --locked -p samplevault-server -j 2
FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates libssl3 libstdc++6 && rm -rf /var/lib/apt/lists/* && useradd -m -u 10001 samplevault && mkdir /data && chown samplevault /data
COPY --from=builder /build/target/release/samplevault-server /usr/local/bin/samplevault-server
USER samplevault
WORKDIR /data
ENV CLOUD_DATA_DIR=/data/cloud BIND_ADDR=0.0.0.0:8787
ENTRYPOINT ["samplevault-server"]
