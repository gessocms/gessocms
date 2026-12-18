# Docs site

Static docs for GessoCMS. Pre-alpha. Built with [Zola](https://www.getzola.org/) 0.23.6. Output is **zero JavaScript** (search is off). Palette: ink `#0A0A0B`, paper `#FAFAFA`, line `#E8E8EC`, accent `#7C6CFF`. No third-party fonts.

`public/` is gitignored. CI's `docs` job in `.github/workflows/ci.yml` installs the pinned Zola tarball, runs `zola build`, and treats broken internal links as errors (`[link_checker] internal_level = "error"`).

The live site is a Cloudflare Worker `gessocms-docs` (`wrangler.jsonc`) that serves `./public` at `https://docs.gessocms.com`. Deploy: `zola build && wrangler deploy` from this folder. Do not commit `public/`.

## Why Zola

Zola is a single binary that turns Markdown and a handful of templates into HTML and CSS. That matches the product goal (small, fast, little to attack) better than a Node docs stack.

VitePress and Docusaurus would ship a client runtime. mdBook's UI and search are still JS. Eleventy can emit zero-JS HTML, but then we would maintain a Node toolchain next to the editor's. Zola is one pinned binary in CI and nothing in the browser.

Tradeoff: contributors who want a live preview install Zola, or read the Markdown as-is. CI builds the site on every PR.

## Preview

```sh
# https://github.com/getzola/zola/releases — pin v0.23.6
zola serve
zola build   # writes public/
```

`base_url` in `zola.toml` is `https://docs.gessocms.com`. `zola serve` overrides it locally. Markdown is not run through Tera (`skip_content_templating`) so code samples and ASCII diagrams stay literal. Nav groups live in `zola.toml` → `extra.nav_groups`. Tables are wrapped in `.table-scroll` by `templates/page.html` and `templates/index.html`.

Architecture on the site tracks `docs/ARCHITECTURE.md`. If they disagree, the file in `docs/` is the source of truth for implementers.

Documented flags, env vars, and HTTP paths must match `crates/gesso-server`. Do not invent endpoints.
