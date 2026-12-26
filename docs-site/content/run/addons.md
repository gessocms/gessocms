+++
title = "Blocks and tools from others"
description = "Add an add-on from a file, choose what its program may do, and turn on the tools that come with Gesso."
weight = 44
[extra]
picture = "The add-ons of a site, with the tools that come with Gesso"
caption = "Nothing is loaded from anywhere by itself."
group = "Set it up"
+++

1. **Open Settings, then Add-ons**

<!-- picture -->

2. **Choose Tools, From others, and Add from a file**
   Gesso shows what the file brings and what its program may do. Choose only add-ons of people you trust.
3. **Use its blocks**
   They are under **Add** in **Build** and in **Add something here**.

## What happens then

An owner does this under **Settings → Add-ons → Tools → From others**.

1. Choose **Add from a file** and pick the file. If its author gave you a web address, open **Load it from an address** and enter the address and the SHA-256 that the author gave you with it. Gesso loads the file once, and refuses it when the SHA-256 does not fit.
2. Look at what it brings: its author, its license, an example of each block, and what its program asks to do. Nothing has changed yet.
3. Choose **Install**.

Its blocks are now in **Add content** with all the others. What is written in a block belongs to your page. Whoever may write can change its words, links and pictures, and whoever may change the design can change its look.

**Remove** works once none of its blocks is on a page any more. The message names the pages.

## What a program may do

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

## If it went wrong

- **The file is refused.** The message says what is wrong with it. Tell its author.
- **It cannot be removed.** A page still uses one of its blocks. Gesso names the page.
- **A block shows nothing.** Its program failed or is switched off. The page says so in the editor.

## A newer version

Add the file of a newer version the same way. All blocks on your pages follow it, and live pages are published again. The two versions before it are kept under **History and source**, from where you can go back.

Gesso never looks for newer versions by itself. If the author gave an address for it, **Look for an update** asks there once.

## The tools that come with Gesso

**Settings → Add-ons → Tools** installs exporters compiled into the binary. They are not a sandbox and they do not run in the visitor's browser as a CMS plugin system. Config is stored per site and applied on the next `gesso publish`.

| Id | Label | Effect |
| --- | --- | --- |
| `reading-time` | Reading time | Estimated minutes after the first heading. |
| `home-link` | Home link | A link to the home page between the site header and the content of every other page. |
| `table-of-contents` | Table of contents | The headings of a page as links, under its first heading. Closed until somebody opens it, unless **Show it open** is on. Not on the home page, nor with fewer than two such headings. No JavaScript. |
| `external-links-noopener` | External links | `rel="noopener noreferrer"` on off-site http(s) links. Optional new tab. |
| `rss-feed` | RSS feed | Writes `/feed.xml` and links it from each document head. |
| `llms-txt` | llms.txt | Publishes `/llms.txt` with pages and optional summaries. |
| `json-ld-article` | JSON-LD Article | schema.org Article in the page head (not executable script). |
| `contact-form` | Contact form | Static HTML form after the content of every page, above the footer. It posts to your HTTPS endpoint. No JavaScript. |
| `brand` | Brand network | One head office and a website for each location, see [One brand, many websites](@/run/brand-network.md). |
| `publish-stats` | Publish stats | Writes `/analytics.json` with per-page word and heading counts. |

[**Locations**](@/run/locations.md) is installed in the same place and is more than an exporter: a page for each shop of a chain, and one change for many of them.

What these write into a page takes its font, colors and margins from the theme, and its words from the language of the site. Labels that you change stay as you wrote them.

The address of the contact form is printed in every page, so it must not hold a user name or password. With such an address from an older version, the form is left out until an owner corrects it.

Owners install, enable, disable, and configure them (`GET /api/editor/sites/{id}/extensions` and the install / enable / config routes). Everyone else can read the catalog.

The appearance document says which **shared parts** stand around every page, and holds the **navigation** links and the **theme**. Those also take effect on the next export. See [First site](@/build/shared-parts.md#the-header-and-the-footer).

What other people made is under **From others** beside them, see [Add-ons from others](@/run/addons.md). There is no store, and nothing is downloaded without your click.

## For whoever runs the server

| Flag | Env | Default | Meaning |
| --- | --- | --- | --- |
| `--addon-hosts` | `GESSO_ADDON_HOSTS` | any public host | Hosts that add-ons may be loaded from, separated by commas, or `none`. |
| `--no-addon-programs` | `GESSO_NO_ADDON_PROGRAMS` | off | Never run a program of an add-on, whatever an owner allows. Blocks have no program and stay. |
