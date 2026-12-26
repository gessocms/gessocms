+++
title = "Install"
description = "Install the gesso binary, pull the GHCR image, or build from source."
+++

You need Rust (see `rust-toolchain.toml`, currently 1.100.1) and, for a source build of the editor, Node 24.

## One-line installer

After a `v*` GitHub release:

```sh
curl -fsSL https://raw.githubusercontent.com/gessocms/gessocms/main/install.sh | sh
```

`install.sh` detects Linux or macOS (`x86_64` or `aarch64`), downloads that asset, and checks its SHA-256 against `SHA256SUMS` from the same tag. It installs to `~/.local/bin/gesso` unless you set `GESSO_INSTALL_DIR`. Pin a tag with `GESSO_VERSION=v1.0.0`. The new binary must run on your computer before it replaces the old one.

A newer Gesso that is there already stays: an older one does not open a site that a newer one has changed. To install the older one anyway, name it with `GESSO_VERSION`, and see [going back](@/operations.md).

With [cosign](https://docs.sigstore.dev/cosign/system_config/installation/) on your computer, the installer also checks that the checksums were signed by the release workflow of this repository. `GESSO_REQUIRE_SIGNATURE=1` makes it stop when it cannot check that. To read the script before you run it, download it first.

Windows: download `gesso-x86_64-pc-windows-msvc.exe` from the [releases](https://github.com/gessocms/gessocms/releases) page and check it against `SHA256SUMS`.

Until the first tag, build from source below.

### Homebrew

Each release contains a formula, `gesso.rb`, with the checksums of its files. It is listed in `SHA256SUMS` itself. There is no tap to install it from yet <span class="planned">planned</span>.

### Check a download

```sh
sha256sum --check --ignore-missing SHA256SUMS
gh attestation verify gesso-x86_64-unknown-linux-musl --repo gessocms/gessocms
gh attestation verify oci://ghcr.io/gessocms/gessocms:latest --repo gessocms/gessocms
```

The second and third command ask GitHub where the file and the image were built. [`docs/RELEASING.md`](https://github.com/gessocms/gessocms/blob/main/docs/RELEASING.md) has the same with cosign, what version numbers mean, and how to build a release again and compare.

## Binary from source

```sh
git clone https://github.com/gessocms/gessocms
cd gessocms
(cd editor && npm ci && npm run build)
cargo build --release --locked -p gesso-server
./target/release/gesso
```

That listens on `127.0.0.1:4848`. Data (SQLite, uploads, media) goes in `./data`. Open `http://localhost:4848` — it redirects to `/editor/`. `GET /healthz` returns `ok`.

The process binds `127.0.0.1`, which is the same machine as `localhost`, but browsers treat them as different sites. Use `http://localhost:4848`. If you later add a passkey, the default `--origin` is `http://localhost:4848` and `--rp-id` is `localhost`; a passkey created on `localhost` will not work on `127.0.0.1`.

`--origin` is the URL you type in the browser. It must be `https://…` except on localhost. Passkeys (optional) are bound to `--rp-id`. The full flag table, including `GESSO_SETUP_TOKEN`, is on [Deploy](@/deploy.md#environment-variables).

The editor is embedded in the binary. To work on the UI itself:

```sh
cd editor
npm ci
npm run dev
```

`npm run dev` serves `http://localhost:5173` and proxies `/api` to `:4848`.

## Docker

Tagged multi-arch images (`linux/amd64`, `linux/arm64`) publish to GHCR on each `v*` tag:

```sh
docker pull ghcr.io/gessocms/gessocms:latest
```

The image is a multi-stage build: Node 24 compiles the editor, Rust compiles a musl-static `gesso` with the sqlx offline cache, and the runtime is `gcr.io/distroless/static-debian12:nonroot`. There is no shell. The process runs as uid 65532. SQLite and media live on `/data`.

Build it locally from a clone:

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
  ghcr.io/gessocms/gessocms:latest
```

Then open `http://localhost:4848`. `/healthz` returns `ok`. The image HEALTHCHECK runs `gesso --healthcheck`, which probes that same route on loopback. Saved passwords and API keys are encrypted with `GESSO_SECRET`, or with a key generated in the data directory when you do not set one. Copy-paste Compose and reverse-proxy recipes live in [`deploy/`](https://github.com/gessocms/gessocms/tree/main/deploy).

Notes:

- The binary inside the image binds `0.0.0.0:4848` so the published port works. Pin the host mapping to `127.0.0.1` as above until you put a reverse proxy in front. First-run setup in a container always needs a setup token: copy the one the process prints (`docker logs`), or set `GESSO_SETUP_TOKEN` (at least 16 characters).
- `GESSO_DATA_DIR` is `/data`. The volume keeps `gesso.db`, `secret.key`, `uploads/`, and `media/` across restarts.
- `TMPDIR` and `SQLITE_TMPDIR` point at `/data`, so SQLite temp files still work with `--read-only`.
- Distroless has no `sh`, `curl`, or `wget`. Use `--healthcheck` or probe `/healthz` from the host.

Production Compose, reverse proxies, and the full environment-variable table are in [Deploy](@/deploy.md).

## CLI

Without a subcommand, `gesso` serves the editor and APIs. `gesso --version` prints the crate version. `gesso --healthcheck` GETs `/healthz` on loopback and exits 0 only if the body is `ok`. That flag is **not** an environment variable: setting one would make the main process exit instead of serve.

| Command | Does |
| --- | --- |
| `gesso publish --out <dir>` | Writes the static site. See [Publish](@/publish.md). |
| `gesso backup [--out <file>]` | Writes the database and media to one archive. Works while Gesso runs. |
| `gesso restore [--yes] <file>` | Puts a backup in place and keeps what was there. See [Operations](@/operations.md#backups). |
| `gesso switch --read-only on --offline on` | Closes the site to changes or to visitors, and ends that again with `off`. What an owner closed in the settings stays closed, and the command tells you. Works while Gesso runs. See [Publish](@/publish.md#close-the-site-for-a-while). |
| `gesso mcp [--url <address>]` | Connects a desktop AI app on this computer to the Gesso that runs. See [AI apps](@/ai-apps.md). |
| `gesso erase [--yes]` | Deletes the site, its files, all people, the key and the backups in the data directory. See [Operations](@/operations.md#delete-everything). |
| `gesso content <ls\|get\|set\|publish>` | Reads and writes pages and items of a site with an API key. See [Command line](@/command-line.md). |
| `gesso schema <pull\|push>` | Keeps the content types of a site in a file. See [Command line](@/command-line.md). |
| `gesso media upload <file>` | Sends a file to the media library. See [Command line](@/command-line.md). |
| `gesso types [--out <file>]` | Writes TypeScript types of your content types. See [Command line](@/command-line.md#types). |
| `gesso addon <folder or file>` | Checks an add-on, makes one file of it and prints its SHA-256. See [Add-ons](@/addons.md#make-blocks). |
| `gesso join <invitation>` | Makes this empty website one of a head office. See [One brand, many websites](@/brand-network.md#connect). |
| `gesso reset-owner [--user <email>]` | Prints a one-time link for a locked-out owner. See [Lost access](@/auth.md#lost-access). |

Every server flag except `--healthcheck` also has a `GESSO_*` environment variable. The complete table is on [Deploy](@/deploy.md#environment-variables).
