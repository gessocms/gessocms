+++
title = "Take your content with you"
description = "All pages, posts, pictures and files in one ZIP, as Markdown and as JSON, for another system or to keep."
weight = 57
[extra]
group = "Every site"
+++

1. **Open Settings, then Backups, and choose Download the content (ZIP)**
   The download begins when everything is packed. You can go on working meanwhile.
2. **Open the ZIP**
   `README.txt` in it says what is where.

It needs the right to change the settings. For a copy that Gesso can go back to, make a [backup](@/run/backup.md) instead: this ZIP cannot be restored.

## What is in it

| File | Holds |
| --- | --- |
| `site.json` | Name, languages, content types with their fields, the menu and the look, forms, old addresses |
| `pages.json` | Every page, shared part and layout, with all blocks |
| `content/<type>.json` | Every item of a content type, with all fields |
| `media.json` | Every file of the library: name, description, size, captions |
| `media/` | The files themselves, as they were uploaded |
| `pages/`, `shared/`, `content/<type>/` | The same pages, shared parts and items as Markdown |

The JSON files are complete. Drafts are in them, and for a page that is online and has a newer draft, both.

The Markdown files are for reading, and for programs such as Hugo, Astro or Jekyll. Each has what visitors see. A draft that was never online has `draft: true`. The fields stand in front as YAML, and the first text with formats is the body:

```md
---
title: "Opening hours"
photo: "../../media/shop-window-3f09ab12cd34.jpg"
draft: false
slug: "opening-hours"
date: "2026-12-26T09:00:42Z"
gesso: {"id":"01MAS70VERRCD0G35889YHYVMG","state":"online","type":"posts"}
---

We open at **nine**.
```

What Markdown has no form for, such as a film, is HTML there. A form, a list of posts or the block of an add-on is a comment, and complete in the JSON.

**Not in it:** the trash, the history, answers to forms, statistics, people and their accounts, passwords and keys. A [backup](@/run/backup.md#what-a-backup-holds) has these.

## From the command line

```sh
gesso export --data-dir ./data --out content.zip
```

It works while Gesso runs. A file that is there is not replaced. If a file of the library is missing on the disk, the command says so and goes on.

## Bring it to another system

- **A program that reads Markdown** takes the folders as they are. Adjust the names of the fields if it expects others.
- **A program that reads JSON** takes one list for each content type. A picture is named by its `id`, and `media.json` says which file that is.
- **Another Gesso** should get a [backup](@/run/move.md), which has everything.

We looked at the ZIP with the importer of Gesso and a reader of YAML, not with every other system.
