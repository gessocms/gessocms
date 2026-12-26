+++
title = "Write an extension"
description = "A folder with a description, a template and styles becomes a block. With a program it can do more."
weight = 69
[extra]
group = "Most asked for"
+++

An extension is called **add-on** in the editor. You need no server and no store: the result is one file.

1. **Start from an example**
   [`examples/addons`](https://github.com/gessocms/gessocms/tree/main/examples/addons) has two of them.
2. **Describe the block in `addon.json`**
   Say what people fill in and what they can choose.
3. **Write the template and the styles**
4. **Check it and pack it**
   Gesso says what is wrong, or writes the file and prints its SHA-256.

```sh
gesso addon examples/addons/opening-hours
```

5. **Add the file to your site**
   Under **Settings**, then **Add-ons**: [Blocks and tools from others](@/run/addons.md).

## If it went wrong

- **`gesso addon` refuses it.** The message names the file and the line. Correct it and run the command again.
- **The block is on the page, but empty.** The fields are empty, and the template hides what is empty.
- **The styles do nothing.** They count only inside the block. A rule for `body` reaches nothing.

## The folder

An add-on starts as a folder. [`examples/addons/opening-hours`](https://github.com/gessocms/gessocms/tree/main/examples/addons/opening-hours) is a complete one.

```text
opening-hours/
  addon.json          what it is
  blocks/week.html    the template of the block "week"
  blocks/week.css     its styles
  blocks/week.png     a small picture of it, if you like (.webp and .jpg too)
```

`gesso addon opening-hours` checks everything, writes `opening-hours-1.0.0.gesso-addon.json` and prints its SHA-256. The same folder always makes the same file. `gesso addon <file>` checks a finished one.

## `addon.json`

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

## The template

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

## The styles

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

## Without Rust

Any language that makes WebAssembly without imports will do. The module exports

- its `memory`,
- `gesso_alloc(length: i32) -> i32`, which gives the address of so many free bytes, and
- for each use the function in the table, `(address: i32, length: i32) -> i64`. The answer is `address << 32 | length`.

Both texts are JSON in UTF-8. The answer is `{ "ok": … }`, or `{ "error": "…" }` with a sentence for the owner of the site.

A call that somebody waits for has 0.5 seconds, a file or a run by itself 20 seconds. The memory ends at 64 MB, an answer at 16 MB, `program.wasm` at 2 MB and the whole file at 3 MB.

## The license

What holds for programs that run inside Gesso is in the [questions about the license](https://github.com/gessocms/gessocms/blob/main/docs/LICENSE_FAQ.md).
