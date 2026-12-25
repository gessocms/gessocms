# Docs site

Static docs for GessoCMS. Built with [Zola](https://www.getzola.org/) 0.23.6. Search is a small same-origin script (`search.js`, `find.mjs`) over the whole text in Zola's `fuse_json` index. Which section a word is in, it reads from [All topics](content/topics.md), which lists every heading. Look for words as it does with `zola build && node ../.github/scripts/check-docs-search.mjs public`. Palette: ink `#0A0A0B`, paper `#FAFAFA`, line `#E8E8EC`, accent `#FF4823` / `#E53E1B`. Geist is self-hosted (`static/geist.woff2`). `favicon.*`, `wordmark.svg` and `og.png` are written by `assets/brand/make.mjs`; change them there.

`public/` is gitignored. CI's `docs` job in `.github/workflows/ci.yml` installs the pinned Zola tarball, runs `zola build`, and treats broken internal links as errors (`[link_checker] internal_level = "error"`).

The live site is a Cloudflare Worker `gessocms-docs` (`wrangler.jsonc`) that serves `./public` at `https://docs.gessocms.com`. Deploy: `zola build && wrangler deploy` from this folder. Do not commit `public/`.

## Why Zola

Zola is a single binary that turns Markdown and a handful of templates into HTML and CSS. That matches the product goal (small, fast, little to attack) better than a Node docs stack.

VitePress and Docusaurus would ship a large client runtime. Eleventy can emit HTML, but then we would maintain a Node toolchain next to the editor's. Zola is one pinned binary in CI.

Search fetches `search_index.en.json` (about 135 KB compressed) and `/topics/` from the same origin when somebody enters its box. CSP allows `'self'` scripts, fonts, and connect; Cloudflare Web Analytics is the only third-party script host.

## Preview

```sh
# https://github.com/getzola/zola/releases — pin v0.23.6
zola serve
zola build   # writes public/
```

`base_url` in `zola.toml` is `https://docs.gessocms.com`. `zola serve` overrides it locally. Markdown is not run through Tera (`skip_content_templating`) so code samples and ASCII diagrams stay literal. Nav groups live in `zola.toml` → `extra.nav_groups`. Tables are wrapped in `.table-scroll` by `templates/page.html` and `templates/index.html`.

Architecture on the site tracks `docs/ARCHITECTURE.md`. If they disagree, the file in `docs/` is the source of truth for implementers.

Documented flags, env vars, and HTTP paths must match `crates/gesso-server`. Do not invent endpoints.
