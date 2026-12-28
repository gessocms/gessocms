# Docs site

The docs of Gesso, built with [Zola](https://www.getzola.org/) 0.23.6. `zola build` writes `public/`, which is not committed. `zola serve` shows the pages while you write.

The live site is a Cloudflare Worker, `gessocms-docs` in `wrangler.jsonc`, that serves `./public` at `https://docs.gessocms.com`. Deploy with `zola build && wrangler deploy` in this folder.

## Where a page goes

| Folder | For somebody who wants to |
| --- | --- |
| `content/write` | write and design a website in the editor |
| `content/run` | install Gesso, look after it, bring a site to it, or decide |
| `content/build` | write programs, extensions, or Gesso itself |

A page is about one thing to do. It says what to press, in the words of the editor, shows a picture, and says what to do if it went wrong. How it works inside comes last or in `content/build`.

The menu is made from the files. In the head of a page, `weight` is the place in the menu and `group` under `[extra]` the heading above it. A new page or heading also goes into [All topics](content/topics.md), which the search reads too.

When a page or a heading is renamed or removed, its old address goes into `static/moved.json`, and into `static/_redirects` as the server knows it.

## Pictures

`node docs-site/scripts/pictures.mjs` in the main folder starts `target/debug/gesso`, carries out the steps of the pages in a browser, and takes every picture in light and dark. It stops at a step that does not work. Names after the command take only those pictures. It needs the packages of `e2e/` and the editor built into the program.

A page names its picture in its head, with what it shows (`picture`) and the line below it (`caption`), both under `[extra]`. It stands where the page says `<!-- picture -->`. Its file is `static/pictures/<folder>-<page>-light.webp`, and `-dark` for the dark one. Those with `-phone-` show the part that matters, 480 pixels wide, because nobody can read the whole window on a phone. The script finds that part itself; `near` names another one. `node assets/pictures.mjs` takes these pictures and those of the website. A picture that is not there ends the build.

## What is checked

| Command | What it finds |
| --- | --- |
| `zola build` | a wrong link to a page or a heading, a missing picture |
| `python3 .github/scripts/check-docs-links.py` | links and sections in the files, old addresses, pictures nobody uses |
| `node .github/scripts/check-docs-search.mjs docs-site/public` | headings that are not in All topics, and words that the search has to find. `.github/scripts/docs-questions.txt` lists what people ask, with the page that answers |
| `node scripts/look.mjs <folder> <port>` | on a phone and on a desk: words or pictures too small to read, boxes that the keyboard cannot reach or scroll, contrast. The script says how to build the folder |
| `cargo test -p gesso --test docs` | commands and requests that do not work |
| `npm test` in `packages/client` | the programs in the pages about the client and webhooks |

Commands in a page are blocks with `sh`. The test runs them from top to bottom in one folder, against a site of its own. A line before a block says otherwise: `<!-- not run: why -->`, `<!-- keeps running -->`, or `<!-- file: name -->`. The test explains them.

`content/build/api-reference.md` and `content/build/write-api-reference.md` are written by a test. Change the documents beside `openapi.rs`, then run `UPDATE_SNAPSHOTS=1 cargo test -p gesso-server openapi`.

## The rest

- Markdown is not read as a template (`skip_content_templating`), so examples stay as they are.
- The search is `static/search.js` and `static/find.mjs`, over the index that Zola writes. Pages of Write and Run come before Build. `find.mjs` also holds the everyday words that the docs do not use; when somebody does not find a page, add their question to the list and their word there. It asks no other server. Cloudflare Web Analytics is the only script from elsewhere.
- `favicon.*`, `wordmark*.svg` and `og.png` are written by `assets/brand/make.mjs`. Change them there.
- `docs/ARCHITECTURE.md` decides if it and `content/build/inside.md` disagree.
