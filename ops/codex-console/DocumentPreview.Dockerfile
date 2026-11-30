FROM ubuntu:26.04@sha256:d66b366dac61b575bee2aef07e9c26e8070096fbe84a3d4d3eb0da069b5d76db
RUN apt-get update && apt-get install -y --no-install-recommends libreoffice-writer libreoffice-calc libreoffice-impress fonts-liberation fonts-noto-cjk && rm -rf /var/lib/apt/lists/*
ENV HOME=/tmp
ENTRYPOINT ["/usr/bin/libreoffice","-env:UserInstallation=file:///tmp/profile","--headless","--nologo","--norestore","--convert-to","pdf","--outdir","/output"]
