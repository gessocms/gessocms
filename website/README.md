# website

The website at [gessocms.com](https://gessocms.com): one page of plain HTML and CSS. It loads nothing from another host and counts nobody. Its only script (`src/page.ts`) moves the brush, copies the commands and closes the menu on a phone.

| | |
| --- | --- |
| `src/page.mjs` | The words and the structure. |
| `src/style.css`, `src/page.ts` | The look, and the script. The brush is the one of the sign-in page (`editor/src/auth/brush.ts`). |
| `data/site.json` | Addresses, and what exists already. |
| `data/speed.json` | What the speed table shows. `scripts/speed.mjs` writes it. |
| `pictures/` | Photographs of the app. `scripts/pictures.mjs` takes them. |
| `public/` | Copied as it is: the font, and the headers for Cloudflare. |
| `dist/` | The finished website, written by `scripts/build.mjs`. Not committed. |

Logo files come from [`assets/brand`](../assets/brand/mark.mjs).

## Look at it

```sh
cd website
npm ci
npm run build
node scripts/serve.mjs     # http://localhost:5012
npm test                   # links, headers, and that nothing comes from another host
```

`npm run look` opens it at eight widths, light and dark, with [axe](https://github.com/dequelabs/axe-core), with less motion and without scripts. It uses the browser of `e2e/` (`cd e2e && npm ci` first). `CHROMIUM=/path/to/one` takes another browser.

`npx wrangler dev` runs it as Cloudflare does.

## When something is ready

The page does not name what does not exist yet. `data/site.json` turns it on:

- `demo`: the address of the public demo. The button **Try the demo** then takes the place of **Read the docs**.
- `install`: the address of the installer. The commands then change from building the source to the installer. Set it when a release is out **and** the address answers with `install.sh`.
- `suggestions`: `true` when AI apps can suggest changes. Take the pictures again first: the script then also takes `review` and `phone-review`, and the build stops without them.

## New pictures

Whenever the editor looks different:

```sh
(cd editor && npm ci && npm run build) && cargo build -p gesso-server
(cd e2e && npm ci)
node website/scripts/pictures.mjs            # all of them
node website/scripts/pictures.mjs edit       # only this one
```

The script starts a Gesso of its own, makes the site of a flower shop, changes a price and opens the publish panel, and photographs that in the light and the dark look. It contacts nothing but this computer. Look at the pictures before you commit them. The README shows `edit`.

## The speed table

It says "Not measured yet" until the systems of [`bench/`](../bench/README.md) have been measured on one machine:

```sh
node website/scripts/speed.mjs     # reads bench/results/
```

It writes all systems or none, with the machine and the date. Write down a system that is faster than Gesso like any other.

## Deploy

```sh
cd website
npm ci
npx wrangler deploy
```

Wrangler builds the page first. Headers and cache rules are in `public/_headers`; unknown addresses get `404.html`. Keep **Web Analytics** off for this zone, or at least its automatic setup: it adds a script of another host to the page, which the policy refuses.

### www

`run_worker_first` is `false`, so files on the apex are served from Cloudflare's asset server without the Worker. The Worker therefore does not see requests for existing files on `www.gessocms.com`. Use a Redirect Rule on the zone ([Redirect from www to root](https://developers.cloudflare.com/rules/url-forwarding/examples/redirect-www-to-root/)):

- When: wildcard pattern, request URL `https://www.*`
- Then: target URL `https://${1}`, status 301, preserve query string

The Worker (`src/worker.js`) keeps its redirect for requests that do reach it.
