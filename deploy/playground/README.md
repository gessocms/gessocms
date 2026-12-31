# Playground on Cloudflare Containers

Visitor → Worker on `playground.gessocms.com` → one Container (Durable Object) running `gesso --playground`. Disk is ephemeral. Idle sleep is one hour; a hard alarm destroys the sandbox after two hours. The visitor is mapped with a signed cookie `id.exp.mac`; a forged or expired cookie is ignored and replaced. `/robots.txt` is served by the Worker (disallow all). Crawlers and asset probes do not start a container. New sandboxes are limited to 3 per IP per minute.

`lite` (256 MiB) is enough: Gesso idles around 50 MiB. Outbound internet on the container is off.

## What you need

- Cloudflare **Workers Paid** (Containers).
- Account id in this folder: `npx wrangler whoami`, then add `"account_id": "..."` to `wrangler.jsonc`, or export `CLOUDFLARE_ACCOUNT_ID`.
- A Gesso image that includes `--playground`. After this change is released, `ghcr.io/gessocms/gessocms:latest` is that image. Until then, build from the repo root (`docker build -t gesso .`) and change `Dockerfile` to `FROM gesso` (or your registry tag).
- Custom domain `playground.gessocms.com` on the same Cloudflare zone as the Worker.

## Secrets

```sh
cd deploy/playground
npx wrangler secret put COOKIE_SECRET
```

Use at least 16 random characters. This signs sandbox cookies. Optional, still off unless you set it in the container:

```sh
npx wrangler secret put GESSO_PLAYGROUND_AI_KEY
```

Wrangler secrets on the Worker are not passed into the container. To give the binary a key, put it in `Sandbox.envVars` in `src/index.ts` (then it is in the Worker script). Default is unset: AI stays off.

## Deploy

```sh
cd deploy/playground
npm ci
npx wrangler secret put COOKIE_SECRET
npx wrangler deploy
```

Check the Worker without deploying (no Docker):

```sh
cd deploy/playground
npm ci
npx wrangler deploy --dry-run --outdir dist --containers-rollout=none
```

A full dry-run that builds the container image needs Docker: `npx wrangler deploy --dry-run --outdir dist`. Cloudflare currently warns that the `Container` helper uses the older default scheduling policy; the Durable Object-native policy needs a different class. This Worker stays on the helper.

DNS: in the dashboard, add a custom domain route for `playground.gessocms.com` if `wrangler deploy` did not (the `routes` field in `wrangler.jsonc` asks for it).

## Local binary (no Cloudflare)

```sh
gesso --playground --data-dir ./data-playground --origin http://127.0.0.1:4848 --rp-id 127.0.0.1
```

Open http://127.0.0.1:4848 — you land in the editor.

## Limits we hit

- First boot of a container **builds and publishes the starter**. That can take tens of seconds; the Worker waits on port 4848.
- Cloudflare Containers are **linux/amd64**. The published Gesso image is. Building on Apple silicon needs `--platform linux/amd64`.
- `enableInternet` is false, so the sandbox cannot fetch fonts, mail, or AI even if a setting were opened.
- `max_instances` is 40. Raise it in `wrangler.jsonc` if the playground is busy; each visitor is one instance while awake.
- If Containers is unavailable on the account, the closest substitute is a Fly or Railway machine per sandbox behind the same cookie Worker. Playground mode on the binary does not depend on Cloudflare.
