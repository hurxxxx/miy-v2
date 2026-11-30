FROM ubuntu:26.04@sha256:d66b366dac61b575bee2aef07e9c26e8070096fbe84a3d4d3eb0da069b5d76db
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates python3 git gcc libc6-dev pkg-config libssl-dev && rm -rf /var/lib/apt/lists/*
ENV PATH=/tools:/tools/rust/bin:/tools/node/bin:/usr/bin:/bin HOME=/home/work
WORKDIR /work/app
