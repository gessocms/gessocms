# Gesso as a finished program for Linux, for a computer that cannot build the image
# of this checkout: run.mjs --linux <file>, and program.mjs makes the file. The program
# needs nothing beside it, so the image is empty but for that. The rest is as in
# ../../../Dockerfile, whose base only adds certificates and names of users.
FROM scratch
COPY gesso /gesso
COPY --chown=65532:65532 data /data
ENV GESSO_ADDR=0.0.0.0:4848 GESSO_DATA_DIR=/data HOME=/data TMPDIR=/data SQLITE_TMPDIR=/data
WORKDIR /data
VOLUME ["/data"]
EXPOSE 4848
USER 65532:65532
HEALTHCHECK --interval=30s --timeout=3s --start-period=5s --retries=3 CMD ["/gesso", "--healthcheck"]
ENTRYPOINT ["/gesso"]
