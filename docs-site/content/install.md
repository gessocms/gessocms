+++
title = "Install"
description = "Build GessoCMS from source, or run the Docker image."
+++

There is no tagged release yet. Install means building the `gesso` binary or the Docker image from `main`. Signed release binaries and a published image registry are <span class="planned">planned</span>.

You need Rust (see `rust-toolchain.toml`, currently 1.100.1) and, for the editor, Node 24.

## From source

```sh
git clone https://github.com/gessocms/gessocms
cd gessocms
cargo build --release -p gesso-server
./target/release/gesso
```

That listens on `127.0.0.1:4848` and creates `gesso.db` in the working directory.

Useful flags (also env vars):

| Flag | Env | Default |
| --- | --- | --- |
| `--addr` | `GESSO_ADDR` | `127.0.0.1:4848` |
| `--database-url` | `GESSO_DATABASE_URL` | `sqlite://gesso.db` |

The editor is a separate Vite app today. Embedding it in the binary is <span class="planned">planned</span>. To work on the UI:

```sh
cd editor
npm ci
npm run dev
```

`npm run dev` serves `http://localhost:5173` and proxies `/api` to `:4848`.

## Docker

The image is a multi-stage build: Node 24 compiles the editor, Rust compiles a musl-static `gesso`, and the runtime is `gcr.io/distroless/static-debian12:nonroot`. There is no shell. The process runs as uid 65532. SQLite lives on `/data`.

Nothing is pushed to a registry yet. Build it locally:

```sh
docker build -t gesso .
```

Run it with a read-only root filesystem. Only `/data` is writable:

```sh
docker run --read-only \
  --cap-drop ALL \
  --security-opt no-new-privileges \
  --mount type=volume,src=gesso-data,dst=/data \
  -p 127.0.0.1:4848:4848 \
  gesso
```

Then open `http://127.0.0.1:4848`. `/healthz` returns `ok`.

Notes:

- The binary inside the image binds `0.0.0.0:4848` so the published port works. Pin the host mapping to `127.0.0.1` as above. There is **no authentication** yet; do not publish this port to a network you do not trust.
- `GESSO_DATABASE_URL` defaults to `sqlite:///data/gesso.db`. The volume keeps the file across restarts.
- `TMPDIR` and `SQLITE_TMPDIR` point at `/data`, so SQLite temp files still work with `--read-only`.
- Distroless has no `sh`, `curl`, or `wget`. Health checks belong on the host or in the orchestrator, against `/healthz`.
- The process listens for **SIGINT**. `docker stop` sends that because the image sets `STOPSIGNAL SIGINT`. SIGTERM would not shut it down cleanly today.
- The editor is built in an earlier stage and copied to `editor/dist` for a future embed. The runtime image is the binary only, so it stays small.

Rebuild after pulling `main`. A published image tag is <span class="planned">planned</span>.
