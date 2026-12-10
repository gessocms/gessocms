# syntax=docker/dockerfile:1
#
# Multi-stage image: editor (Vite) + statically linked `gesso` on
# distroless/static. No shell, non-root, ready for a read-only rootfs.
#
#   docker build -t gesso .
#   docker run --read-only --cap-drop ALL --security-opt no-new-privileges \
#     --mount type=volume,src=gesso-data,dst=/data \
#     -p 127.0.0.1:4848:4848 gesso
#
# Distroless has no curl/wget; probe http://127.0.0.1:4848/healthz from
# the host or orchestrator. The server shuts down on SIGINT (not SIGTERM).

# -----------------------------------------------------------------------------
# Editor. Output lands at editor/dist, the path rust-embed will use once
# the binary starts serving the UI. Until then the runtime image stays
# binary-only so it can be scratch-small.
# -----------------------------------------------------------------------------
FROM node:24-bookworm-slim AS editor
WORKDIR /src/editor
COPY editor/package.json editor/package-lock.json ./
RUN npm ci
COPY editor/ ./
RUN npm run build

# -----------------------------------------------------------------------------
# Statically linked musl binary. Bundled SQLite (libsqlite3-sys + cc) is
# compiled with musl-gcc so the result has no glibc and no libsqlite3.so.
# -----------------------------------------------------------------------------
FROM rust:1.100.1-bookworm AS builder
WORKDIR /src

RUN apt-get update \
    && apt-get install -y --no-install-recommends musl-tools musl-dev \
    && rm -rf /var/lib/apt/lists/*

ARG TARGETARCH
RUN case "${TARGETARCH:-$(uname -m)}" in \
      amd64|x86_64) t=x86_64-unknown-linux-musl ;; \
      arm64|aarch64) t=aarch64-unknown-linux-musl ;; \
      *) echo "unsupported architecture: ${TARGETARCH:-$(uname -m)}" >&2; exit 1 ;; \
    esac \
    && echo "$t" >/rust-target \
    && rustup target add "$t" \
    && mkdir -p .cargo \
    && printf '[target.%s]\nlinker = "musl-gcc"\nrustflags = ["-C", "target-feature=+crt-static", "-C", "relocation-model=static"]\n' "$t" > .cargo/config.toml

# rust-toolchain.toml is not copied: this image already is 1.100.1, and
# copying it would make rustup install rustfmt/clippy we do not need.
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY --from=editor /src/editor/dist ./editor/dist

ENV CARGO_INCREMENTAL=0 \
    RUSTFLAGS="-C target-feature=+crt-static -C relocation-model=static"

# ET_EXEC static, not static-pie (ET_DYN). Distroless/static rejects
# pie-without-interpreter with "exec ...: no such file or directory".
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked --target "$(cat /rust-target)" -p gesso-server \
    && cp "target/$(cat /rust-target)/release/gesso" /gesso \
    && chmod 755 /gesso \
    && file /gesso \
    && readelf -h /gesso | grep -q 'EXEC (Executable file)' \
    && ! readelf -l /gesso | grep -q INTERP

RUN mkdir -p /data && chown 65532:65532 /data

# -----------------------------------------------------------------------------
# Runtime: ca-certs + passwd for uid 65532, nothing else. No shell.
# Binary owned by root (executable, not writable). SQLite lives on /data.
# -----------------------------------------------------------------------------
FROM gcr.io/distroless/static-debian12:nonroot

COPY --from=builder /gesso /gesso
COPY --from=builder --chown=65532:65532 /data /data

ENV GESSO_ADDR=0.0.0.0:4848 \
    GESSO_DATABASE_URL=sqlite:///data/gesso.db \
    HOME=/data \
    TMPDIR=/data \
    SQLITE_TMPDIR=/data

WORKDIR /data
VOLUME ["/data"]
EXPOSE 4848
STOPSIGNAL SIGINT
USER nonroot:nonroot
ENTRYPOINT ["/gesso"]
