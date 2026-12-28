+++
title = "Work from the command line"
description = "Read, write and publish content, keep content types in a file, upload files and write types."
weight = 78
[extra]
group = "Programs"
+++

1. **Make a [key](@/build/write-api.md)**
2. **Say which site, and list its pages**

```sh
export GESSO_URL=https://www.example.com
export GESSO_KEY=gso_…
gesso content ls
```

3. **Take a post, change the file and send it back**

```sh
gesso content get posts/opening-hours > hours.json
gesso content set posts/opening-hours hours.json --publish
```

Without `GESSO_URL` it asks `http://127.0.0.1:4848`. Every other address has to begin with `https://`, so that nobody reads the key on the way. `--key` exists too, but other programs on the computer can see it there.

## If it went wrong

- **It ends with 1.** The line above says why.
- **It says that the draft was changed.** Somebody else edited it since your `get`. Get it again.
- **`push` was refused in the middle.** What came before it stays. Correct the file and run it again.

## Content

```sh
gesso content ls                                  # pages
gesso content ls posts --state draft
gesso content ls posts --filter 'price[gte]=10' --sort=-price --json
gesso content get posts/opening-hours > hours.json
gesso content set posts/opening-hours hours.json --publish
gesso content publish posts/opening-hours pages/docs/setup
```

A page is `pages/` and its address, and the home page is `pages/index`. An item is the slug of its content type and its own.

`set` takes what `get` printed. That has the `revision` in it, so nothing is written when somebody changed the draft in between. A file with nothing but fields works too, `{ "title": "First", "price": 3 }`, and leaves out what should stay as it is. If the page or item is not there, it is made. `-` reads from standard input.

## Content types

```sh
gesso schema pull                 # writes gesso.schema.json
gesso schema push                 # shows what is different, asks, changes the site
gesso schema push --check         # only shows it, and ends with 1 if there is something
```

Keep the file with the code of your site. Then a second site, or the one of a colleague, gets the same content types with `push`.

| Option | What it does |
| --- | --- |
| `--yes` | Does not ask. Needed where nobody can answer, such as in a build. |
| `--delete` | Also deletes the content types and fields that the file does not have, **with everything in them**. Without it, they stay. |
| `--accept-loss` | Goes on when a field gets another type and some values do not fit it. They are lost. |

Content types and fields are found by `slug` and `key`. So when you rename one of those in the file, `push` makes a new one. Rename it in the editor instead, and pull.

`push` makes one change after another. If one is refused, those before it stay, and running it again goes on from there.

## From one site to another

`gesso promote` compares two installations of a site and brings pages, design and menu from one to the other. See [Try out changes first](@/build/staging.md).

## Media

```sh
gesso media upload harbour.jpg --alt 'The harbour in the morning'
```

Prints the id, which goes into a field of an item, and the address. A file that is there already is not added twice.

## Types

```sh
gesso types --out src/content.ts
```

Writes every content type as an interface of TypeScript, for the [client](@/build/write-api.md#typescript). Run it again when the fields change. `schema:read` is enough for it.

## In a build

This checks on every change that the site has the content types your code expects:

```yaml
- run: gesso schema push --check
  env:
    GESSO_URL: https://www.example.com
    GESSO_KEY: ${{ secrets.GESSO_KEY }}
```
