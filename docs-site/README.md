# Docs site

Static docs for GessoCMS. Pre-alpha. Pages: introduction, install, first site, editor, AI, publish, API, architecture, security, contributing. CI runs `zola build` in the existing `docs` job.

## Why Zola

Zola is a single binary that turns Markdown and a handful of templates into HTML and CSS. Search is off, so the output has **no JavaScript**. That matches the product goal (small, fast, little to attack) better than a Node docs stack.

VitePress and Docusaurus would ship a client runtime and a default chrome that is hard to strip. mdBook is closer, but its UI and search are still JS. Eleventy can also emit zero-JS HTML; we would then be maintaining a Node toolchain next to the editor's. Zola is one pinned binary in CI (`0.23.6`) and nothing in the browser.

Tradeoff: contributors who want a live preview install Zola, or read the Markdown as-is. CI builds the site on every PR.

## Preview

```sh
# https://github.com/getzola/zola/releases — pin v0.23.6
zola serve
```

`zola build` writes to `public/` (gitignored). The stylesheet is `static/style.css`. Palette: ink `#0A0A0B`, paper `#FAFAFA`, line `#E8E8EC`, accent `#7C6CFF`. No third-party fonts, no analytics.

`base_url` in `zola.toml` is `https://docs.gessocms.com`. The site is deployed to Cloudflare as a static-assets Worker (`gessocms-docs`, see `wrangler.jsonc`): run `zola build` then `wrangler deploy` from this folder. `zola serve` overrides the base URL locally.

Architecture on the site tracks `docs/ARCHITECTURE.md`. If they disagree, the file in `docs/` is the source of truth for implementers.
