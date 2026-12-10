+++
title = "Editor"
description = "The canvas, Design and Content tabs, and media uploads."
+++

Open `/editor/` after you [sign in](@/first-site.md). Click an element on the canvas to select it. The layers panel on the left is the same tree.

## Design

The Design tab edits the selected node: spacing, type, color, and layout (display, flex, grid). Changes apply to the canvas as you type. Undo and redo are in the top bar.

## Content

The Content tab is pages and collections as rows, not the visual tree. You can add a collection, add fields, and add items (draft or published). Item data is the field values. Viewers can read this tab; only owners and editors can write.

## Media

The Media button in the top bar opens the library. Upload JPEG, PNG, GIF, WebP, or SVG. The server sniffs the bytes (it does not trust the filename or `Content-Type`), re-encodes rasters so metadata is stripped, and stores 480 / 960 / 1600 px variants when the image is large enough.

Files live under `{data_dir}/media/`. Public URLs look like `/media/<hash>.png`. The picker is loaded the first time you click Media, so it is not in the initial editor script.

Default upload cap is 10 MiB (`--media-max-bytes`). Viewers can list media; they cannot upload or delete.
