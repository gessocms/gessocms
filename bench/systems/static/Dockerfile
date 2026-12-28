# Zola writes the pages, nginx sends them. Without the internet, with the file here:
#   docker build --build-context build-arm64=<folder with zola.tgz> …   (offline.mjs)
FROM debian:bookworm-slim@sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c AS build-amd64
ADD --checksum=sha256:8f5132b3522412d04e395e0b25f6d68613ad272a873e54a2b3ebf664873024a4 https://github.com/getzola/zola/releases/download/v0.23.6/zola-v0.23.6-x86_64-unknown-linux-gnu.tar.gz /zola.tgz

FROM debian:bookworm-slim@sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c AS build-arm64
ADD --checksum=sha256:266448fffbf7c7004ca399d0e76dd699541771096d8a42aede98cebe2a029d02 https://github.com/getzola/zola/releases/download/v0.23.6/zola-v0.23.6-aarch64-unknown-linux-gnu.tar.gz /zola.tgz

FROM build-${TARGETARCH} AS zola

FROM debian:bookworm-slim@sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c
COPY --from=zola /zola.tgz /
# Zola does not start on a computer without certificates, and asks nobody here.
COPY --from=nginx:1.30.9-alpine@sha256:83cc137be6094da4a311e2882a048eb15d463ff06250f4c05dd611d27468bdce /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/
RUN tar -xzf /zola.tgz -C /usr/local/bin zola && zola --version
COPY site /site
COPY publish.sh /usr/local/bin/publish
WORKDIR /site
CMD ["sleep", "infinity"]
