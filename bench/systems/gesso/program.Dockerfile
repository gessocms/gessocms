# Gesso as a finished program for Linux, for a computer that cannot build the image
# of this checkout: run.mjs gesso --linux <file>. The program is what differs. The
# rest is as in ../../../Dockerfile, on Debian instead of an image without a shell.
FROM debian:bookworm-slim@sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c
COPY gesso /gesso
RUN mkdir /data && chown 65532:65532 /data
ENV GESSO_ADDR=0.0.0.0:4848 GESSO_DATA_DIR=/data HOME=/data TMPDIR=/data SQLITE_TMPDIR=/data
WORKDIR /data
VOLUME ["/data"]
EXPOSE 4848
USER 65532:65532
HEALTHCHECK --interval=30s --timeout=3s --start-period=5s --retries=3 CMD ["/gesso", "--healthcheck"]
ENTRYPOINT ["/gesso"]
