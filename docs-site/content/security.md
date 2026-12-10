+++
title = "Security"
description = "Threat model, what is true in the tree today, planned controls, and how to report a vulnerability."
+++

GessoCMS is pre-alpha. Treat any deployment as an experiment on a trusted machine. Do not put the editor port on the public internet. This page says what the code actually does, what we intend to do, and how to report a problem.

## Reporting a vulnerability

Do not open a public issue for a security problem.

Use GitHub's private vulnerability reporting: [report a vulnerability](https://github.com/gessocms/gessocms/security/advisories/new). Only maintainers can see it.

Include what you found, how to reproduce it, the version or commit, and what an attacker could do. If you want credit, say how you would like to be named.

Until the first release, only `main` gets security fixes.

## What is true in the tree today

Honesty first. The skeleton does **not** implement the controls listed under "planned" below.

| Fact | Why it matters |
| --- | --- |
| The binary serves `GET /` and `GET /healthz`. Nothing else. | The attack surface of the HTTP server is two routes and no cookie, session, or upload parser. |
| Default listen address is `127.0.0.1:4848`. | A local `cargo run` is not reachable from other hosts unless you pass `--addr`. |
| Docker sets `GESSO_ADDR=0.0.0.0:4848`. | Needed so `-p` works. You must keep the published port on `127.0.0.1` (see [Install](@/install.md)). |
| There is no authentication. | Anyone who can reach the port can hit every route that exists. |
| SQLite is created on first start, foreign keys on. | No network database to expose. The file is the data. |
| Crates are `#![forbid(unsafe_code)]`. | No `unsafe` in this workspace. Dependencies still have their own rules. |
| AGPL-3.0-only, lockfiles committed, CI on every PR. | Builds are reproducible enough to inspect. |

`/healthz` returning `ok` is intentional and unauthenticated. It does not include version, config, or database paths. Keep it that way.

## Threat model

Three surfaces, once the product exists. Only the first row is real today, and it is a placeholder page.

| Surface | Who | What we assume | Goal |
| --- | --- | --- | --- |
| Process + SQLite file | Anyone with local filesystem or Docker volume access | They own the data | Disk permissions and the volume, not app auth, are the boundary |
| Editor HTTP | Browser users, anyone who can reach `--addr` | Hostile if reachable | Authn, CSRF, CSP, lockout — all <span class="planned">planned</span> |
| Published site | The public | Hostile | Static files. No app code in the request path |
| Content API <span class="planned">planned</span> | The public | Hostile, read-only | No mutations; no private drafts |
| Outbound fetch (AI, import) <span class="planned">planned</span> | The server, tricked by a URL | SSRF, data exfil | Egress allowlist, no link-local, no file URLs |

We do not currently have a notion of "untrusted plugin code". Native plugins are out of scope. WASM plugins, when they exist, run in a sandbox with explicit permissions.

### What we are not defending against yet

- A local user who can read `gesso.db` or the Docker volume.
- Anyone who can already run processes as the `gesso` user.
- Physical access, compromised build machines, or a malicious crate on crates.io (beyond pinning `Cargo.lock` and watching CI).

## Why static publish is the main control

The plan is: visitors get HTML, CSS, and images from a folder or a CDN. The `gesso` process is for editors and for the content API. That split is the difference between "CMS RCE is a site-wide incident" and "the public site is files".

Until publish exists, **running `gesso` is the site**. That is the opposite of the long-term model. Do not reverse-proxy the editor port as if it were the public site.

## Planned controls

Each row is a control we intend to ship, the failure it addresses, and a sketch of the rule. None of these are in the binary yet.

### Editor and API

**Passkeys (WebAuthn), sessions, roles (owner / editor / viewer).** Passwords are a dump target. Passkeys keep a secret on the device. Sessions should be random tokens stored as hashes, with expiry. Viewers cannot mutate.

**CSRF tokens on editor mutations.** Cookie sessions plus cross-site POST is the classic browser CSRF path. Mutations under `/api/editor/` should need a token the attacker cannot read. Cross-origin requests should fail CORS for credentialed editor calls.

**Content-Security-Policy with no inline scripts.** The editor is a static bundle. If we never need `unsafe-inline`, XSS that only injects a `<script>` tag or an inline handler does not run. This is cheaper than a filter on every field. It requires the HTML we emit (editor and published pages) to cooperate: no inline handlers, hashes or nonces if a nonce is unavoidable.

**Rate limits per IP and per account, login lockout.** Passkey ceremony and any remaining secret-guessing should slow down. Lockout is for repeated failures on one account, not a global ban on an office NAT without care.

**Audit log.** Who published, who changed a role, who kept an AI proposal. Useful after an incident; not a preventative control.

### Data in and data out

**Egress allowlist for AI and import.** The server will fetch URLs the user did not fully control (imported HTML, model callbacks). Without an allowlist this is SSRF: `http://169.254.169.254/`, `http://127.0.0.1:4848/`, `file:///data/gesso.db`. Default deny. Permit the AI provider hosts the operator configured, and nothing else, unless the operator adds a host. Block link-local, loopback, and non-HTTP(S) schemes.

**Upload validation by sniffed content type and size; re-encode images.** Do not trust `Content-Type` or the file extension. Reject anything that is not a configured type. Re-encoding images strips polyglot payloads that are both a JPEG and HTML. Store by content hash so two uploads of the same bytes collapse.

**AI never applies a change by itself.** A proposal is a `changes` row with `source = ai` and `status = proposed`. The user keeps or undoes it. A stolen API key should not be enough to rewrite the live tree without that step. Bring-your-own-key: the key stays on the operator's server; it is not sent to a Gesso-hosted proxy.

### Plugins and releases

**WASM plugins in wasmtime, with capabilities.** No `dlopen`, no native extension path. A plugin that needs network or disk should ask; default is compute-only.

**Signed releases.** Once there are binaries, checksums and signatures so `gesso` on a server can be compared to GitHub. Until then, build from a commit you chose.

## Docker hardening

The image is built to shrink what a container break buys.

| Property | How | Residual risk |
| --- | --- | --- |
| No shell | `distroless/static`, `ENTRYPOINT` JSON | An RCE still runs as the `gesso` process |
| No libc in the image | musl-static binary | musl bugs instead of glibc; supply chain is the builder, not the runtime |
| Non-root | uid 65532 (`nonroot`) | Root in the container is not required to bind 4848 |
| Read-only rootfs | `--read-only`; SQLite and temp on `/data` | Must mount `/data`; misconfig that omits the volume makes the process fail closed |
| Dropped capabilities | `--cap-drop ALL`, `no-new-privileges` | Still needs `NET_BIND` if you ever bind :80; we use 4848 |
| Binary not writable | `/usr/bin/gesso` owned by root, executed by nonroot | A write to the volume cannot replace the binary |
| Health check out of band | no curl in the image | Orchestrator must probe `/healthz` over the network |

Recommended run flags are on [Install](@/install.md). A compose file that publishes `4848:4848` without `127.0.0.1` is a mistake until auth exists.

There is no `HEALTHCHECK` in the Dockerfile on purpose: Distroless cannot run a shell healthcheck, and we will not add a second binary just to curl ourselves.

`STOPSIGNAL SIGINT` matches the server, which waits on `ctrl_c` (SIGINT) only. Changing that to SIGTERM is a server change, not an image change.

## What we will not do

- Broker AI keys through a Gesso-operated service.
- Load native plugins (`.so` / `.dll`) into the process.
- Ship a default that binds `0.0.0.0` outside Docker. Docker is the exception, and the docs keep `-p 127.0.0.1:…`.
- Put secrets in the image. `GESSO_*` comes from the environment or flags at run time.

## Supply chain

- `Cargo.lock` and `editor/package-lock.json` are committed. CI builds `--locked`.
- The Docker image is built in CI and not pushed. A digest-pinned publish to a registry is <span class="planned">planned</span>.
- The docs site is static HTML and CSS. No search JS, no analytics, no third-party widgets.

If you find a hole in this story, use the private advisory form, not a public issue.
