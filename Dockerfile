# Multi-stage image: editor (Vite) + statically linked `gesso` on
# distroless/static. No shell, non-root, ready for a read-only rootfs.
#
#   docker build -t gesso .                              more than 8 GB of memory
#   docker build -t gesso --build-arg LEAN_BUILD=1 .     6 GB, a larger program
#   docker run --read-only --cap-drop ALL --security-opt no-new-privileges \
#     --mount type=volume,src=gesso-data,dst=/data \
#     -p 127.0.0.1:4848:4848 gesso
#
# Distroless has no curl/wget. HEALTHCHECK runs `/gesso --healthcheck`,
# which GETs http://127.0.0.1:4848/healthz over the loopback.

# -----------------------------------------------------------------------------
# Editor. Output lands at editor/dist, the path rust-embed will use once
# the binary starts serving the UI. Until then the runtime image stays
# binary-only so it can be scratch-small.
# -----------------------------------------------------------------------------
FROM node:24-bookworm-slim@sha256:115c0283a4266dd3efe6c0cd3841738842d8fd66fb8b4fd2eebbaee2ff7d27b8 AS editor
WORKDIR /src/editor
COPY editor/package.json editor/package-lock.json ./
RUN --mount=type=cache,target=/root/.npm npm ci --ignore-scripts
COPY editor/ ./
# The editor takes styles, blocks and sections from the crates, and its languages
# the texts of the server and the starters. All of them, or a new file is missing.
COPY crates /src/crates
COPY templates /src/templates
RUN npm run build

# -----------------------------------------------------------------------------
# Workspace manifests only. A new crate does not require Dockerfile edits.
# -----------------------------------------------------------------------------
FROM rust:1.100.1-bookworm@sha256:ee8a3230f0354f37138a93947f3e75893448215e160623e125340aa2da114b1d AS manifests
WORKDIR /src
COPY crates ./crates
RUN find crates -type f ! -name Cargo.toml -delete

# -----------------------------------------------------------------------------
# Statically linked musl binary. Bundled SQLite (libsqlite3-sys + cc) is
# compiled with musl-gcc so the result has no glibc and no libsqlite3.so.
# -----------------------------------------------------------------------------
FROM rust:1.100.1-bookworm@sha256:ee8a3230f0354f37138a93947f3e75893448215e160623e125340aa2da114b1d AS builder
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

# Time stamps of the files inside the program. A release passes the time of the
# commit, so that building it again gives the same program.
ARG SOURCE_DATE_EPOCH=0
# The last one is what .cargo/config.toml sets elsewhere.
ENV CARGO_INCREMENTAL=0 \
    SOURCE_DATE_EPOCH=$SOURCE_DATE_EPOCH \
    LIBSQLITE3_FLAGS="-DSQLITE_DEFAULT_MEMSTATUS=0 -DSQLITE_ENABLE_QPSG" \
    SQLX_OFFLINE=true

# 1 builds with less memory, see deploy/lean.toml.
ARG LEAN_BUILD=
COPY deploy/lean.toml /lean.toml
RUN [ "$LEAN_BUILD" != 1 ] || cat /lean.toml >> .cargo/config.toml

# scripts/build-needs.py measures with what this stage has up to here.
#
# rust-toolchain.toml is not copied: this image already is 1.100.1, and
# copying it would make rustup install rustfmt/clippy we do not need.
COPY Cargo.toml Cargo.lock ./
COPY --from=manifests /src/crates ./crates

# Dependency layer: dummy sources so Cargo.lock crates land in an image
# layer that GHA cache-from can reuse. Cache mounts are not exported.
RUN for d in crates/*; do \
      mkdir -p "$d/src"; \
      printf 'pub fn _deps() {}\n' > "$d/src/lib.rs"; \
      if grep -q '^\[\[bin\]\]' "$d/Cargo.toml"; then \
        printf 'fn main() {}\n' > "$d/src/main.rs"; \
      fi; \
      if grep -q '^\[\[bench\]\]' "$d/Cargo.toml"; then \
        mkdir -p "$d/benches"; \
        grep -A1 '^\[\[bench\]\]' "$d/Cargo.toml" \
          | sed -n 's/^name = "\(.*\)"/\1/p' \
          | while read -r n; do \
              printf 'fn main() {}\n' > "$d/benches/$n.rs"; \
            done; \
      fi; \
    done \
    && cargo build --release --locked --target "$(cat /rust-target)" -p gesso \
    && rm -rf crates/*/src

# What changes with every commit is a stage of its own. So GitHub can keep the
# one above, which only changes with Cargo.lock, and nothing of this.
FROM builder AS program
COPY crates ./crates
COPY .sqlx ./.sqlx
COPY templates ./templates
COPY --from=editor /src/editor/dist ./editor/dist

# ET_EXEC static, not static-pie (ET_DYN). Distroless/static rejects
# pie-without-interpreter with "exec ...: no such file or directory".
RUN find crates -name '*.rs' -exec touch {} + \
    && cargo build --release --locked --target "$(cat /rust-target)" -p gesso \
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
FROM gcr.io/distroless/static-debian12:nonroot@sha256:afa5c872c891853ca7fcf1f12c3edb23f7eeef36189728842dd51042ff57f7ab

LABEL org.opencontainers.image.title="Gesso" \
      org.opencontainers.image.description="Visual CMS in one program that publishes plain files" \
      org.opencontainers.image.source="https://github.com/gessocms/gessocms" \
      org.opencontainers.image.documentation="https://docs.gessocms.com" \
      org.opencontainers.image.licenses="AGPL-3.0-only"

COPY --from=program /gesso /gesso
COPY --from=program --chown=65532:65532 /data /data

ENV GESSO_ADDR=0.0.0.0:4848 \
    GESSO_DATA_DIR=/data \
    HOME=/data \
    TMPDIR=/data \
    SQLITE_TMPDIR=/data

WORKDIR /data
VOLUME ["/data"]
EXPOSE 4848
USER nonroot:nonroot
HEALTHCHECK --interval=30s --timeout=3s --start-period=5s --retries=3 \
  CMD ["/gesso", "--healthcheck"]
ENTRYPOINT ["/gesso"]
