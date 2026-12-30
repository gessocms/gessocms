# website

The website at [gessocms.com](https://gessocms.com): one page of plain HTML and CSS, in English, Portuguese (`/pt-br/`) and Spanish (`/es/`). The files here load nothing from another host. Cloudflare adds one script to the pages that it sends, which counts visits without cookies (**Web Analytics**). The script of every page (`src/page.ts`) moves the brush, copies the commands, closes the menu on a phone and lets the keyboard scroll what is too wide. A page that needs one of its own names it as `script`, as `src/pages/playground.mjs` does with `src/playground.ts`, and only that page loads it.

| | |
| --- | --- |
| `src/words/` | The words, one file for each language. A test holds them against the English ones. |
| `src/page.mjs` | The structure. |
| `src/style.css`, `src/page.ts` | The look, and the script. The brush is the one of the sign-in page (`editor/src/auth/brush.ts`). |
| `data/site.json` | Addresses, and what exists already. |
| `data/speed.json` | What the speed tables show. `scripts/speed.mjs` writes it. |
| `data/showcase.json` | Websites that people sent in for `/showcase`. |
| `examples/` | Finished sites, published by Gesso from its own starters. `scripts/examples.mjs` makes them from the list in `data/examples.json`. |
| `pictures/` | Photographs of the app (`scripts/pictures.mjs`) and of the examples (`scripts/examples.mjs`). |
| `public/` | Copied as it is: the font, and the headers for Cloudflare. |
| `dist/` | The finished website, written by `scripts/build.mjs`. Not committed. |

Logo files come from [`assets/brand`](../assets/brand/mark.mjs).

## Look at it

With Node 24.2 or later, as the scripts ask Node whether they were started themselves:

```sh
cd website
npm ci
npm run build
node scripts/serve.mjs     # http://localhost:5012
npm test                   # links, headers, and that nothing comes from another host
```

`npm run look` opens it at eight widths, light and dark, with [axe](https://github.com/dequelabs/axe-core), with large text, less motion, a slow script and no script, and on paper. It uses the browser of `e2e/` (`cd e2e && npm ci` first). `CHROMIUM=/path/to/one` takes another browser.

`npx wrangler dev` runs it as Cloudflare does.

## When something is ready

The page does not name what does not exist yet. `data/site.json` turns it on:

- `demo`: the address of the public demo. The button **Try the demo** then takes the place of **Read the docs**.
- `install`: the address of the installer. The buttons then say **Install**, and the commands change from building the source to the installer. Set it to `https://gessocms.com/install.sh` when a release is out. The website serves `install.sh` of this repository there from its first deploy; until a release is out the script says so and installs nothing.
- `suggestions`: `true` when AI apps can suggest changes. Until then the page leads with the AI of the editor. Take the pictures again first: the script then also takes `review` and `phone-review`, and the build stops without them.

## The prices

The section **Pricing** begins with the free program and goes on with what we run for people. Its numbers stand in `plans` and `cloudMore` of each language; a test compares them. The buttons write to `sales` in `data/site.json`.

## A website for the showcase

`/showcase` shows the examples, and before them the websites in `data/showcase.json`. While that list is empty the page does not mention them. People send theirs with the form **A website made with Gesso** (`.github/ISSUE_TEMPLATE/website.yml`). Look at the website first, then add:

```json
{ "id": "corner-bakery", "title": "Corner Bakery", "url": "https://bakery.example/", "about": { "en": "…", "pt-BR": "…", "es": "…" } }
```

It needs two pictures of its start page as a phone shows it, in the size of those of the examples: `pictures/site-corner-bakery.webp` (780 by 910) and `pictures/site-corner-bakery-small.webp` (390 by 455).

## New pictures

Whenever the editor or a starter looks different, `node assets/pictures.mjs` in the main folder makes everything again that shows them: the examples, the pictures here, and those of the docs. Only for the website:

```sh
(cd editor && npm ci && npm run build) && cargo build -p gesso
(cd e2e && npm ci)
node website/scripts/examples.mjs            # the example sites and their pictures
node website/scripts/pictures.mjs            # all pictures of the editor
node website/scripts/pictures.mjs edit       # only this one
```

Both start a Gesso of their own. The second one makes the site of a flower shop, changes a price and opens the publish panel, and photographs that in the light and the dark look. It contacts nothing but this computer. Look at the pictures before you commit them. The README shows `edit`.

The examples stand in folders of this website, so `examples.mjs` puts the folder in front of their addresses and their styles into files, keeps only the WebP pictures, and switches off their forms. The rest is what Gesso wrote. A line on top of each page says that it is an example and that its names are made up.

## The speed tables

Until the systems of [`bench/`](../bench/README.md) have been measured on one machine, the page says nothing about speed. Then it shows the tables:

```sh
node website/scripts/speed.mjs     # reads the last run in bench/results/
```

It writes all systems or none, with the machine and the date. Each number is the median of all rounds of `bench/run.mjs` with 500 posts. It refuses results with a number or a round missing, of a commit with changes, or more than two weeks apart. Systems that are only an API get a table of their own, with Gesso measured by its API too. Write down a system that is faster than Gesso like any other.

## Deploy

```sh
cd website
npm ci
npx wrangler deploy
```

Wrangler builds the page first. The build puts the styles into the pages, so that a phone draws them at once, and their hashes into the policy. Headers and cache rules are in `public/_headers`; unknown addresses get `404.html`. **Web Analytics** with its automatic setup counts the visits; the policy allows its script and no other from outside.

### www

`run_worker_first` is `false`, so files on the apex are served from Cloudflare's asset server without the Worker. The Worker therefore does not see requests for existing files on `www.gessocms.com`. Use a Redirect Rule on the zone ([Redirect from www to root](https://developers.cloudflare.com/rules/url-forwarding/examples/redirect-www-to-root/)):

- When: wildcard pattern, request URL `https://www.*`
- Then: target URL `https://${1}`, status 301, preserve query string

The Worker (`src/worker.js`) keeps its redirect for requests that do reach it.
