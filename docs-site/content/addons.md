+++
title = "Add-ons from others"
description = "Install add-ons that other people made, decide what their programs may do, and make an add-on of your own."
+++

An add-on brings blocks for your pages, a small program, or both. It is one file, and it ends in `.gesso-addon.json`. There is no store: you get the file from its author.

The eleven tools that come with Gesso are something else, see [Integrations](@/integrations.md#first-party-extensions).

## Use one

An owner does this under **Settings → Add-ons → Tools → From others**.

1. Choose **Add from a file** and pick the file. If its author gave you a web address, open **Load it from an address** and enter the address and the SHA-256 that the author gave you with it. Gesso loads the file once, and refuses it when the SHA-256 does not fit.
2. Look at what it brings: its author, its license, an example of each block, and what its program asks to do. Nothing has changed yet.
3. Choose **Install**.

Its blocks are now in **Add content** with all the others. What is written in a block belongs to your page. Whoever may write can change its words, links and pictures, and whoever may change the design can change its look.

**Remove** works once none of its blocks is on a page any more. The message names the pages.

### Newer versions

Add the file of a newer version the same way. All blocks on your pages follow it, and live pages are published again. The two versions before it are kept under **History and source**, from where you can go back.

Gesso never looks for newer versions by itself. If the author gave an address for it, **Look for an update** asks there once.

### What a program may do

A program does nothing after it is installed. An owner ticks what it may do, one by one:

| It may | What that means |
| --- | --- |
| Change pages for visitors | It gets the finished HTML of each page before visitors do, and can change words, pictures and plain formatting. Scripts, forms, frames and styles stay as they are, and it cannot add any. The page in the editor does not show these changes. |
| Check entries | It reads an entry before it is published and can point out problems. It cannot stop anybody. |
| Write entries to a file | It reads all entries of one type of content, drafts too, when somebody asks for the file. |
| Read entries from a file | What it finds waits as a suggestion until somebody accepts it. |
| Work by itself | Every hour, day or week it reads what is published, and can suggest changes and new entries. Somebody has to accept them. |

It has no way to files, to the network, to accounts, to the clock or to other sites, and it keeps nothing from one time to the next. Each run may use a limited amount of work, time and memory, and is stopped after that. A page that it fails on is published without its changes, and the screen says what went wrong.

When a newer version asks for something that you have not allowed, it does not get it until you tick it.

### For whoever runs the server

| Flag | Env | Default | Meaning |
| --- | --- | --- | --- |
| `--addon-hosts` | `GESSO_ADDON_HOSTS` | any public host | Hosts that add-ons may be loaded from, separated by commas, or `none`. |
| `--no-addon-programs` | `GESSO_NO_ADDON_PROGRAMS` | off | Never run a program of an add-on, whatever an owner allows. Blocks have no program and stay. |

## Make blocks

An add-on starts as a folder. [`examples/addons/opening-hours`](https://github.com/gessocms/gessocms/tree/main/examples/addons/opening-hours) is a complete one.

```text
opening-hours/
  addon.json          what it is
  blocks/week.html    the template of the block "week"
  blocks/week.css     its styles
  blocks/week.png     a small picture of it, if you like (.webp and .jpg too)
```

`gesso addon opening-hours` checks everything, writes `opening-hours-1.0.0.gesso-addon.json` and prints its SHA-256. The same folder always makes the same file. `gesso addon <file>` checks a finished one.

### addon.json

```json
{
  "gesso": 1,
  "id": "opening-hours",
  "name": "Opening hours",
  "version": "1.0.0",
  "author": "Ada Example",
  "license": "MIT",
  "about": "A list of days with the hours you are open.",
  "website": "https://example.com/opening-hours",
  "updates": "https://example.com/opening-hours/newest.json",
  "blocks": [
    {
      "id": "week",
      "name": "Opening hours",
      "about": "Days and hours, with a note below.",
      "search": "times schedule closed",
      "fields": [
        { "id": "title", "name": "Heading", "type": "text", "start": "Opening hours" }
      ],
      "options": [
        { "id": "lines", "name": "Lines between days", "type": "flag", "start": true }
      ]
    }
  ]
}
```

`website` and `updates` can be left out. At `updates` stands `{ "version": "1.1.0", "address": "https://…", "sha256": "…" }`.

**`fields`** are what people write. `type` is `text` (with `"lines": true` for several lines), `number`, `link`, `picture`, or `list`, which has `fields` of its own for its entries. `start` is what a new block shows.

**`options`** are its look. `type` is `flag`, `number` (with `min` and `max`) or `choice` (with `choices`, each an `id` and a `name`). Each needs a `start`.

### The template

```html
<div class="{{look}}">
  {{#if photo}}{{picture photo "24rem"}}{{/if}}
  <h2>{{title}}</h2>
  <ul>
    {{#each days as entry}}
      <li><strong>{{entry.day}}</strong> {{entry.hours}}</li>
    {{else}}
      <li>Closed</li>
    {{/each}}
  </ul>
  {{#if more and label}}<a href="{{more}}">{{label}}</a>{{/if}}
</div>
```

- `{{…}}` shows a value. It is always escaped, so it stays text.
- `{{#if …}}`, `{{else if …}}`, `{{else}}` and `{{/if}}` choose. An empty text, a missing picture, `0` and an empty list count as no.
- `{{#each list as entry}}` goes through a list. In it, `index`, `first` and `last` say where you are.
- `{{picture photo "24rem"}}` writes a picture in all its sizes. The text says how wide it is shown, like the `sizes` of an `img`.
- Between the braces you can use `and`, `or`, `not`, `==`, `!=`, `<`, `<=`, `>`, `>=`, `+`, `-`, `*`, `/`, `%`, `a ? b : c`, brackets, texts in quotes and numbers.
- There are nine functions: `count(list)`, `upper(text)`, `lower(text)`, `round(number)`, `min(a, b)`, `max(a, b)`, `number(value)` or `number(value, 2)` for two places, `date(text)` or `date(text, "medium")` and `contains(text, part)`. Numbers and dates are written in the language of the page.

A template has the usual elements for text, lists, tables and drawings. Scripts, forms, frames, `style` attributes and `h1` are not among them. A mistake is refused with its line when you run `gesso addon`.

### The styles

Write rules for the elements and classes of your template. They apply only inside your block: Gesso puts a class in front of each selector, and a prefix in front of each class. `&` is the block itself. `@media`, `@supports`, `@container` and `@keyframes` work.

Styles cannot load anything, so there is no `url()`, `@import` or `@font-face`, and `position` can only be `relative`, `absolute` or `static`. Use the colors and fonts of the site: `color: inherit`, `currentColor`, `var(--site-accent)`.

The page of a visitor and the page in the editor are drawn by the same code. A block has no JavaScript.

## Write a program

A program is a WebAssembly module. [`crates/gesso-addon`](https://github.com/gessocms/gessocms/tree/main/crates/gesso-addon) lets you write one in Rust, and [`examples/addons/entry-notes`](https://github.com/gessocms/gessocms/tree/main/examples/addons/entry-notes) is a complete one with tests.

```rust
use gesso_addon::{CheckEntry, Finding};

fn check(ask: CheckEntry) -> Result<Vec<Finding>, String> {
    let longest = ask.settings.number("longest").unwrap_or(60.0) as usize;
    if ask.entry.title.chars().count() <= longest {
        return Ok(vec![]);
    }
    Ok(vec![Finding::new("Search results cut this title.").at("title")])
}

gesso_addon::export!(check_entry = check);
```

`addon.json` says what it asks for. `settings` are like the `options` of a block, with `text` as one more type, and an owner fills them in.

```json
"program": {
  "uses": ["entries.check"],
  "settings": [
    { "id": "longest", "name": "Longest title", "type": "number", "start": 60, "min": 10, "max": 200 }
  ]
}
```

| `uses` | Function | Gets | Gives |
| --- | --- | --- | --- |
| `pages.change` | `change_page` | `page` (`path`, `title`, `lang`) and `html`, the inside of its `body` | the HTML |
| `entries.check` | `check_entry` | `collection`, `entry` | a list of `{ "message", "field"? }` |
| `entries.export` | `export_entries` | `format`, `collection`, `entries` | `{ "text" }` or `{ "base64" }` |
| `entries.import` | `import_entries` | `format`, `collection`, `file` | a list of `{ "title", "slug"?, "description"?, "fields" }` |
| `schedule` | `run` | `now`, `collections`, `entries` | `{ "note", "set": [{ "entry", "field", "value" }], "new": [{ "collection", "title", … }] }` |

All of them get `settings` too. The files need `"formats": [{ "id": "markdown", "name": "List in Markdown", "ending": "md" }]`, and `schedule` needs `"every": "hour"`, `"day"` or `"week"`.

Build it for `wasm32-unknown-unknown`, put the result next to `addon.json` as `program.wasm`, and run `gesso addon`. The `build.sh` of the example does all of it.

### Without Rust

Any language that makes WebAssembly without imports will do. The module exports

- its `memory`,
- `gesso_alloc(length: i32) -> i32`, which gives the address of so many free bytes, and
- for each use the function in the table, `(address: i32, length: i32) -> i64`. The answer is `address << 32 | length`.

Both texts are JSON in UTF-8. The answer is `{ "ok": … }`, or `{ "error": "…" }` with a sentence for the owner of the site.

A call that somebody waits for has 0.5 seconds, a file or a run by itself 20 seconds. The memory ends at 64 MB, an answer at 16 MB, `program.wasm` at 2 MB and the whole file at 3 MB.

### The license

What holds for programs that run inside Gesso is in the [questions about the license](https://github.com/gessocms/gessocms/blob/main/docs/LICENSE_FAQ.md).
