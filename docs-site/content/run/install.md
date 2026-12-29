+++
title = "Install Gesso"
description = "Get the program, start it, make your account and publish a first page on your own computer."
weight = 26
[extra]
picture = "The first screen of a new Gesso, where you make your account"
caption = "The first account is the owner of the site."
group = "Every site"
+++

On Linux and macOS. For Windows and for Docker, see [Windows](#windows) and [With Docker](#with-docker).

1. **Get Gesso**
   This puts the program into `~/.local/bin`. [What the installer does](#what-the-installer-does) says what it checks.

<!-- not run: downloads from GitHub -->
```sh
curl -fsSL https://gessocms.com/install.sh | sh
```

2. **Start it**
   It keeps everything in a folder `data`, in the folder that you start it from.

<!-- not run: the installer puts it there -->
```sh
~/.local/bin/gesso
```

3. **Open `http://localhost:4848`**
   Enter your name, your mail address and a password of at least 15 characters. Use `localhost`, not `127.0.0.1`.

<!-- picture -->

4. **Save the recovery key**
   Gesso shows it once. It lets you in again if you forget your password.
5. **Name the site and choose a starting point**
   Then choose **Create site**. **Home** shows what is left to do.
6. **Publish**
   Replace the made-up details with yours on **Home**, then put the pages online. They are at `http://localhost:4848/`, so far only for you.

Next: [Put your site on the internet](@/run/internet.md), or write [your first post](@/run/blog.md).

## Stop and start again

Press Ctrl+C in the terminal to stop. Start it with the same command in the same folder, and everything is there again.

## If it went wrong

- **`another Gesso … is already using …`** It runs already. Look for the other window, or give this one a folder of its own with `--data-dir`.
- **The address is in use.** Another program listens on port 4848. Start with `--addr 127.0.0.1:4849` and open that port.
- **The page asks for a setup token.** The terminal shows it. You need it when you come from another computer or from a container.
- **You are signed out again at once.** Open `localhost` and not `127.0.0.1`, or serve the editor with https.
- **`editor/dist` is missing while building.** Build the editor first: the program contains it.

More messages and what they mean: [When something does not work](@/run/troubleshooting.md).

## Build it from the source

You need [Rust](https://rustup.rs) and [Node 24](https://nodejs.org). The first build takes minutes and more than 8 GB of memory.

<!-- not run: clones from GitHub and builds the whole program; the CI job "docker" builds the same way -->
```sh
git clone https://github.com/gessocms/gessocms
cd gessocms
(cd editor && npm ci && npm run build)
cargo build --release --locked -p gesso
```

Then start it:

<!-- keeps running -->
```sh
./target/release/gesso
```

## What building needs

Building needs far more than running. The last step joins the whole program at once, so that it gets small. With less memory, `deploy/lean.toml` builds the same program in smaller steps, and it gets larger:

<!-- not run: builds the whole program -->
```sh
cargo build --config deploy/lean.toml --release --locked -p gesso
```

`docker build -t gesso .` builds the image. With less memory, that is `docker build -t gesso --build-arg LEAN_BUILD=1 .`, or `LEAN_BUILD=1` in `deploy/.env` for Docker Compose.

Measured on December 26, 2026 with Gesso 0.0.1 on an Apple M5, compiling the program in a container without swap:

| Build | Memory and cores it had | Most memory | What happened |
| --- | --- | --- | --- |
| as it ships | 7.65 GiB, 10 cores | 7.3 GiB | stopped after 4 min 32 s, in the last step |
| as it ships | 6 GiB, 2 cores | 5.9 GiB | stopped after 2 min 58 s |
| `LEAN_BUILD=1` | 6 GiB, 2 cores | 5.3 GiB | done twice, in 5 min 12 s and 5 min 32 s |
| `LEAN_BUILD=1` | 5 GiB, 2 cores | 4.9 GiB | stopped after 3 min 15 s |

What the build that ships needs in a container is more than this computer could give, and was not measured. On the same Mac without a container, with 24 GB of memory, it took 4 min 45 s, and 5 min 43 s with `deploy/lean.toml`. The program of version 0.1.0 has 36 MiB on a Mac, and 62 MiB with `deploy/lean.toml`.

The files of the build take 1.5 GiB in a container. With Rust, Node and the packages, keep 10 GB of the disk free. `scripts/build-needs.py` measures all of this on your computer.

- **`signal: 9`, `SIGKILL` or `Killed`** in the output means that the memory was not enough. Docker Desktop gives containers only a part of what the computer has: raise it under **Settings → Resources**, or use the smaller build.
- **On a server with 4 GB or less** nothing here helps. Build on another computer and send the result, see [A small server](@/run/internet.md#a-small-server).

## Windows

Download `gesso-x86_64-pc-windows-msvc.exe` from the [newest release](https://github.com/gessocms/gessocms/releases/latest), check it against `SHA256SUMS`, and start it in a folder of its own. Windows warns about it, because it has no certificate from Microsoft.

## What the installer does

`install.sh` detects Linux or macOS (`x86_64` or `aarch64`), downloads the program for it, and checks its SHA-256 against `SHA256SUMS` from the same release. It installs to `~/.local/bin/gesso` unless you set `GESSO_INSTALL_DIR`. Pin a release with `GESSO_VERSION=v0.1.0`. The new program must run on your computer before it replaces the old one.

A newer Gesso that is there already stays: an older one does not open a site that a newer one has changed. To install the older one anyway, name it with `GESSO_VERSION`, and see [going back](@/run/backup.md).

With [cosign](https://docs.sigstore.dev/cosign/system_config/installation/) on your computer, the installer also checks that the checksums were signed by the release workflow of this repository. `GESSO_REQUIRE_SIGNATURE=1` makes it stop when it cannot check that. To read the script before you run it, download it first.

### Check a download

<!-- not run: needs the files of a release -->
```sh
sha256sum --check --ignore-missing SHA256SUMS
gh attestation verify gesso-x86_64-unknown-linux-musl --repo gessocms/gessocms
gh attestation verify oci://ghcr.io/gessocms/gessocms:latest --repo gessocms/gessocms
```

The second and third command ask GitHub where the file and the image were built. [`docs/RELEASING.md`](https://github.com/gessocms/gessocms/blob/main/docs/RELEASING.md) has the same with cosign, what version numbers mean, and how to build a release again and compare.

### Homebrew

Each release contains a formula, `gesso.rb`, with the checksums of its files. It is listed in `SHA256SUMS` itself. There is no tap to install it from yet <span class="planned">planned</span>.

## With Docker

<!-- not run: downloads the image -->
```sh
docker pull ghcr.io/gessocms/gessocms:latest
```

Run it with a read-only root filesystem. Only `/data` is writable:

<!-- not run: starts a container -->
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

For a server, use Docker Compose as in [Put your site on the internet](@/run/internet.md).

## On a Linux server without Docker

`deploy/gesso.service` starts Gesso with the server, as a user of its own that may write to `/var/lib/gesso` and nowhere else, and starts it again if it stops by itself. Nobody has tried this file on a server yet: if something is wrong with it, [say so](https://github.com/gessocms/gessocms/issues).

You need a server with systemd, the program built for its kind of processor, and a web server in front with https. Get the [source](https://github.com/gessocms/gessocms) for the files in `deploy/`, and run these commands in its folder. Did you use the installer? Then the program is `~/.local/bin/gesso` and not `target/release/gesso`:

<!-- not run: needs a Linux server with systemd -->
```sh
sudo install -m 755 target/release/gesso /usr/local/bin/gesso
sudo useradd --system --home-dir /var/lib/gesso --shell /usr/sbin/nologin gesso
deploy/make-env.sh cms.example.com
sudo install -m 600 deploy/.env /etc/gesso.env
sudo install -m 644 deploy/gesso.service /etc/systemd/system/gesso.service
sudo systemctl daemon-reload
sudo systemctl enable --now gesso
```

`make-env.sh` shows the key of the site, which you save in your password manager, and the setup token for the first account. It also leaves both in `deploy/.env`. Once `/etc/gesso.env` is in place, delete that copy.

Then give your web server the two names, as in [step 4 for Caddy](@/run/internet.md), and open the address of the editor.

- **What Gesso says** is in `journalctl -u gesso`.
- **A setting** is a line in `/etc/gesso.env`, with a name from [All settings of the server](@/run/settings.md). It counts after `sudo systemctl restart gesso`.
- **Other commands**, such as `gesso reset-owner`, need the same user, folder and key:

<!-- not run: needs a Linux server with systemd -->
```sh
sudo systemd-run --pty --uid=gesso --gid=gesso \
  --property=EnvironmentFile=/etc/gesso.env \
  --setenv=GESSO_DATA_DIR=/var/lib/gesso --working-directory=/var/lib/gesso \
  /usr/local/bin/gesso reset-owner
```

- **A new version**: read [Update Gesso](@/run/update.md) first. Then put the new program in the same place with the first command, and restart.

## Which browsers work

For visitors, the pages are plain HTML and CSS. For the editor:

| Browser | What has been tried |
| --- | --- |
| Chromium, which Chrome and Edge are built on | The automatic tests of every change run in it, on a wide screen and at the size of a phone |
| Firefox | Tried once, on December 28, 2026, with Firefox 151 on a Mac: sign in, Home, edit a page in place, reload, select a word, publish, and the finished page at the width of a phone. All of it worked. Nothing tests it with each change |
| Safari on a Mac | Tried once, on December 29, 2026, with the engine of Safari 26.6: create the account and a site, reload, edit a page in place, publish, and the finished page. All of it worked. Nothing tests it with each change |
| Safari on an iPhone or iPad | Nobody has tried it yet |

Real phones have not been tried either, only their screen sizes. If something does not work in your browser, [tell us](https://github.com/gessocms/gessocms/issues) which one and its version.

## Hear of security fixes

Gesso does not update itself. Subscribe to `https://github.com/gessocms/gessocms/releases.atom` in a feed reader, or let your Gesso look once a day: [Hear of a new version](@/run/update.md#hear-of-a-new-version) has both.

## Good to know

The process binds `127.0.0.1`, which is the same machine as `localhost`, but browsers treat them as different sites. Use `http://localhost:4848`. If you later add a passkey, the default `--origin` is `http://localhost:4848` and `--rp-id` is `localhost`; a passkey created on `localhost` will not work on `127.0.0.1`.

`--origin` is the URL you type in the browser. It must be `https://…` except on localhost. Passkeys (optional) are bound to `--rp-id`. The full flag table, including `GESSO_SETUP_TOKEN`, is on [All settings of the server](@/run/settings.md).
