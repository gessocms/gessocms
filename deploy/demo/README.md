# Demo on Cloudflare Containers

One Worker on `playground.gessocms.com` and one Container, always the same, running `gesso --demo`. See [docs/DEMO.md](../../docs/DEMO.md) section B.

The image is built from this repository (`linux/amd64`). Outbound internet on the container is off. It sleeps after 20 minutes with nobody there. `/robots.txt` is served by the Worker (disallow all).

## Deploy

From a machine with Docker, in the Cloudflare account that holds `gessocms.com` (Workers Paid):

```sh
cd deploy/demo
npm ci
export CLOUDFLARE_ACCOUNT_ID=   # npx wrangler whoami
npx wrangler deploy
```

`npx wrangler deploy` builds the image, pushes it to Cloudflare's registry, and attaches the custom domain `playground.gessocms.com` from `wrangler.jsonc`. If the route is missing afterwards, add that custom domain in the dashboard.

Turn off every cache rule for this address.

Then, from another network: open `https://playground.gessocms.com/demo`, change a price, publish, look. A second browser must not see that copy. `curl -I https://playground.gessocms.com/prices/` must lead to `/demo?again`. Point monitoring at `https://playground.gessocms.com/healthz`.

The website button stays off until `demo` in `website/data/site.json` is `https://playground.gessocms.com/demo`. Set that last, once this is live.

## A release image instead of this repo

In `wrangler.jsonc`, under `containers[0].images.base`, add:

```jsonc
"build_vars": { "GESSO_IMAGE": "ghcr.io/gessocms/gessocms:VERSION" }
```

Then `npx wrangler deploy`. From the repo root, the same arg is `docker build --platform linux/amd64 --build-arg GESSO_IMAGE=ghcr.io/gessocms/gessocms:VERSION -f deploy/demo/Dockerfile .`.

## Check without deploying

No Docker:

```sh
cd deploy/demo
npm ci
npx wrangler deploy --dry-run --outdir dist --containers-rollout=none
```

A full image build needs Docker and, often, `LEAN_BUILD=1` if the machine has little memory (`build_vars` / `--build-arg LEAN_BUILD=1`).
