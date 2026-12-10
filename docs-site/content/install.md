+++
title = "Install"
description = "Build the gesso binary, or run the Docker image."
+++

There is no tagged release yet. Install means building from `main`. Signed binaries and a published image registry are <span class="planned">planned</span>.

You need Rust (see `rust-toolchain.toml`, currently 1.100.1) and, for the editor, Node 24.

## Binary

```sh
git clone https://github.com/gessocms/gessocms
cd gessocms
(cd editor && npm ci && npm run build)
cargo build --release --locked -p gesso-server
./target/release/gesso
```

That listens on `127.0.0.1:4848`. Data (SQLite, uploads, media) goes in `./data`. Open `http://127.0.0.1:4848` — it redirects to `/editor/`. `GET /healthz` returns `ok`.

Useful flags (also env vars):

| Flag | Env | Default |
| --- | --- | --- |
| `--addr` | `GESSO_ADDR` | `127.0.0.1:4848` |
| `--data-dir` | `GESSO_DATA_DIR` | `./data` |
| `--database-url` | `GESSO_DATABASE_URL` | `{data_dir}/gesso.db` |
| `--origin` | `GESSO_ORIGIN` | `http://localhost:4848` |
| `--rp-id` | `GESSO_RP_ID` | `localhost` |

`--origin` is the URL you type in the browser. It must be `https://…` except on localhost. Passkeys are bound to `--rp-id`.

The editor is embedded in the binary. To work on the UI itself:

```sh
cd editor
npm ci
npm run dev
```

`npm run dev` serves `http://localhost:5173` and proxies `/api` to `:4848`.

## Docker

The image is a multi-stage build: Node 24 compiles the editor, Rust compiles a musl-static `gesso` with the sqlx offline cache, and the runtime is `gcr.io/distroless/static-debian12:nonroot`. There is no shell. The process runs as uid 65532. SQLite and media live on `/data`.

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

Then open `http://127.0.0.1:4848`. `/healthz` returns `ok`. The image HEALTHCHECK runs `gesso --healthcheck`, which probes that same route on loopback.

Notes:

- The binary inside the image binds `0.0.0.0:4848` so the published port works. Pin the host mapping to `127.0.0.1` as above until you put a reverse proxy in front.
- `GESSO_DATA_DIR` is `/data`. The volume keeps `gesso.db`, `uploads/`, and `media/` across restarts.
- `TMPDIR` and `SQLITE_TMPDIR` point at `/data`, so SQLite temp files still work with `--read-only`.
- Distroless has no `sh`, `curl`, or `wget`. Use `--healthcheck` or probe `/healthz` from the host.

Rebuild after pulling `main`. A published image tag is <span class="planned">planned</span>.

Next: [First site](@/first-site.md).
