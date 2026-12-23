FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates libssl3 libstdc++6 libarchive-tools && rm -rf /var/lib/apt/lists/* && useradd -m -u 10001 r9cloud && mkdir /data && chown r9cloud /data
COPY r9-cloud-server /usr/local/bin/r9-cloud-server
RUN ln -s /usr/local/bin/r9-cloud-server /usr/local/bin/samplevault-server
USER r9cloud
WORKDIR /data
ENV CLOUD_DATA_DIR=/data/cloud BIND_ADDR=0.0.0.0:8787
ENTRYPOINT ["r9-cloud-server"]
