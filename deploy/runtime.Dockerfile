FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates libssl3 libstdc++6 && rm -rf /var/lib/apt/lists/* && useradd -m -u 10001 samplevault && mkdir /data && chown samplevault /data
COPY samplevault-server /usr/local/bin/samplevault-server
USER samplevault
WORKDIR /data
ENV CLOUD_DATA_DIR=/data/cloud BIND_ADDR=0.0.0.0:8787
ENTRYPOINT ["samplevault-server"]
