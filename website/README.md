# website

The landing page at [gessocms.com](https://gessocms.com). Plain HTML and CSS in `public/`, served as static assets by Cloudflare. A small Worker (`src/worker.js`) only handles the www → apex redirect.

## Preview locally

```sh
cd website
npm ci
npx wrangler dev
```

Wrangler is pinned in `package.json`, so `npm ci` installs the version that supports the `compatibility_date` in `wrangler.jsonc`.

## Brand files

`public/favicon.svg` and `public/wordmark.svg` are not committed. Wrangler's `build.command` runs `scripts/copy-brand.mjs`, which copies them from `assets/brand/` (icon.svg becomes favicon.svg), so `wrangler dev` and `wrangler deploy` always use the current brand. Run `npm run copy-brand` to copy them by hand.

## www → apex redirect

`run_worker_first` is `false`, so static assets on the apex are served straight from Cloudflare's asset server without invoking the Worker. Because of that, the Worker does not see requests for existing files on `www.gessocms.com`. Do the www → apex 301 with a Cloudflare Redirect Rule on the zone instead ([Redirect from www to root](https://developers.cloudflare.com/rules/url-forwarding/examples/redirect-www-to-root/)):

- When: wildcard pattern, request URL `https://www.*`
- Then: target URL `https://${1}`, status 301, preserve query string

The Worker keeps its www redirect as a fallback for requests that do reach it.

## Deploy

```sh
cd website
npm ci
npx wrangler deploy
```

Security headers and cache rules live in `public/_headers`. Unknown paths get `public/404.html`. The Open Graph image `public/og.png` is rendered from `assets/brand/wordmark.svg`.
