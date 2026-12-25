+++
title = "Template files"
description = "Take pages to another Gesso site as one file, look at a file before you use it, and give a template to the gallery."
+++

A template file holds pages and everything they need: pictures, forms, shared parts and content types, and the colors and fonts of the site if you want. It ends in `.gesso.zip`. For a page to start others from on the same site, see [Start from a page you have](@/editor.md#start-from-a-page-you-have).

Both ways are under **Design → Layouts**, for people who may change the design.

## Make one

1. Choose **Make a template file**. Give it a name. Say what it is for, who made it and under which licence others may use it.
2. Choose all pages or only some, whether the colors and fonts go along, and whether up to 20 published entries of each content type do.
3. **Continue** shows what is in the file, and what is not. **Download** saves it.

The pages are as their drafts are now. Everybody who gets the file can read all of it, so look at the list. Messages, comments, people, history and settings are never in it. Neither are videos, sounds and documents, your logo, pictures from other websites, a font from a font service, the menu, the button in the header and the text of the footer.

## Use one

1. Choose **Use a template file**, then the file.
2. Look at its pages. You see what is in it, where its links lead, which services it shows something of, and what your site leaves out of it.
3. Tick **Also use its colors and fonts** if you want them. This changes your whole site right away, for visitors too. The menu, the button in the header and the text of the footer always stay yours. Without it, the pages take on your colors and fonts. If your site asks for [approval](@/governance.md), only those who may skip it can change the colors this way.
4. **Add to the site**.

The pages come as drafts, and your own pages stay as they are. An address that is taken gets a number: `/contact-2`. Entries are marked as examples until somebody changes them. When one part cannot be added, nothing is.

### What a file may do

Somebody else may have made the file, so Gesso trusts none of it.

- It is at most 12 MB, with up to 100 pages and 100 pictures of 4 MB each. Files that unpack to far more than they seem to hold are refused.
- Every block and every style is checked like an edit. Something an editor could not have made is refused, and the message says where it is. The same goes for a page that its shared parts make larger than a page can be.
- Scripts, styles as text and HTML are not part of the format. Embedded content is limited to the services that the embed block supports.
- Pictures are made anew like every upload, and SVG drawings are cleaned.
- Pictures and files on other hosts are left out. The preview asks no other host for anything.

What it cannot check is whether the words are true and the links are good. Read them before you publish.

## The format

A zip with `template.json` and the folder `pictures/`, or one folder that has both in it.

```json
{
  "gesso": 1,
  "template": {
    "name": "Open day",
    "about": "One page that invites people to a day at your place.",
    "author": "The Gesso project",
    "licence": "CC0-1.0"
  },
  "pictures": [{ "name": "bunting", "file": "bunting.svg", "alt": "Colored bunting" }],
  "forms": [{ "id": "coming", "title": "Open day", "fields": [{ "label": "Your name", "kind": "text", "required": true }] }],
  "pages": [{
    "slug": "open-day",
    "title": "Open day",
    "tree": {
      "id": "page",
      "kind": "page",
      "children": [
        { "id": "title", "kind": "heading", "text": "Come and look around", "props": { "level": 1, "look": "title" } },
        { "id": "picture", "kind": "image", "props": { "src": "picture:bunting", "alt": "Colored bunting" } },
        { "id": "form", "kind": "form", "props": { "form": "form:coming" } }
      ]
    }
  }]
}
```

| Field | What it holds |
| --- | --- |
| `gesso` | The version of the format, `1`. |
| `template` | `name`, and `about`, `author` and `licence` if there are any. |
| `look` | Colors and fonts, and how the header and the footer look. A menu, a button or a text in it is left out. |
| `design` | Names for colors, sizes and styles beyond the built-in ones. |
| `pictures` | `name`, `file` in `pictures/`, and `alt`. |
| `forms`, `parts`, `collections`, `pages` | What it adds. Up to 20 forms, 40 shared parts, 20 content types and 100 pages. |

`picture:bunting`, `form:coming` and `part:banner` point at something in the file by its name. An `id` has to be used only once on a page; the site gives every block a new one. A field that is not known is an error.

## The gallery

The folder [`gallery/`](https://github.com/gessocms/gessocms/tree/main/gallery) of the project has templates that people gave away, each unpacked in a folder of its own. Zip a folder to use it. To add yours, unzip your file into a new folder there and open a pull request. The [README](https://github.com/gessocms/gessocms/blob/main/gallery/README.md) says what a template needs. A test takes every one of them through the same checks as a file from a stranger.
