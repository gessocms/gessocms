# website

The landing page at [gessocms.com](https://gessocms.com). Plain HTML and CSS in `public/`, served by a small Cloudflare Worker (`src/worker.js`) that also redirects www to the apex.

## Preview locally

```sh
cd website
npx wrangler dev
```

## Deploy

```sh
cd website
npx wrangler deploy
```

Security headers live in `public/_headers`. The Open Graph image `public/og.png` is rendered from `assets/brand/wordmark.svg`.
