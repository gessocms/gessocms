+++
title = "Editor"
description = "The canvas, Design and Content tabs, new pages, publish, versions, and media."
+++

Open `/editor/` after you [sign in](@/first-site.md). Open a page to start in **Edit**. Click a heading, paragraph, link or button on the page and type. Press Enter to keep the change or Escape to cancel. On a phone, choose **Page content** to use the same fields in a list.

## Add or change content

Select an item in **Page content** to change its wording, link destination or image description. Click outside a field to keep the edit. Use **Move up** or **Move down** to change the order within its section.

Choose **+ Add** to insert a block after the selected item. For an image, upload a file or select a thumbnail from your library. Choose **Choose image** on an existing image to replace it.

On desktop, choose **Focus** to hide the side panels. Choose **Exit focus** or press Escape to bring them back. When typing on the canvas, Escape cancels the edit first.

Switch to **Build** for the full layer tree, design controls, collections and AI tools. Select **Edit** to return to writing.

## New page

**Menu → New page** asks for a title and a slug. The slug is lowercase letters, numbers, and hyphens, at most 64 bytes. Leave it empty for the home page. A duplicate slug is rejected. Viewers cannot create pages.

The first page on an empty database also creates a site named Site with domain `localhost`. After that, new pages join the site you already have.

## Publish

**Publish** in the top bar publishes the open page. Later edits use **Publish changes**, which updates the live snapshot without taking the page offline. **Menu → Unpublish** clears it. Both wait for unsaved edits to finish, and they stop if the last save failed. Viewers see them disabled. Writing the static folder is [Publish](@/publish.md) (`gesso publish --out`).

## Versions

**Menu → Versions** saves a named snapshot of the open page, restores one, or deletes it. Restore and save also wait for pending edits, and they refuse to run while a save is stuck. The change log behind undo and redo is stored per page; the top-bar undo and redo buttons are the way you step through it.

## Design

In **Build**, choose **Design** to adjust spacing, typography, color and layout. Changes apply to the canvas as you type. Undo and redo are in the top bar.

## Content

The Content tab is pages and collections as rows, not the visual tree. You can add a collection, add fields, and add items (draft or published). Item data is the field values. Viewers can read this tab; only owners and editors can write.

A new collection starts with one required Title field (`title`, text). **New field** adds another. You can edit a field's name, key, type, required flag, and position, or remove it. Keys are `[a-z][a-z0-9_]*`, at most 64 bytes. Types are `text`, `richtext`, `number`, `date`, `image`, `ref`, and `bool`.

Removing a field deletes that key from every item in the collection. Changing a field's type or key is refused while any items exist (`409`). You can still rename it or change whether it is required; turning required on is refused if any item is missing a valid value.

## Media

**Menu → Media** opens the library. Upload JPEG, PNG, GIF, WebP, or SVG. The server sniffs the bytes (it does not trust the filename or `Content-Type`), re-encodes rasters so metadata is stripped, and stores 480 / 960 / 1600 px variants when the image is large enough.

Files live under `{data_dir}/media/`. Public URLs look like `/media/<hash>.png`. The picker is loaded the first time you click Media, so it is not in the initial editor script.

Default upload cap is 10 MiB (`--media-max-bytes`). Viewers can list media; they cannot upload or delete.
