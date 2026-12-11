+++
title = "Publish"
description = "Publish a page in the editor, then write a static folder with gesso publish."
+++

Publishing a page copies its current draft (slug, title, tree, SEO) into a snapshot. Later edits stay on the draft until you publish again. Visitors and the public API only see the snapshot. Unpublishing clears it. The draft is kept.

In the editor, the top-bar **Publish** button does this for the open page. Owners and editors can use it. Viewers see it disabled. The button waits until pending saves have finished, and it refuses to publish while the last save failed. A published page keeps **Publish changes** (publish the draft again) and **Unpublish**.

The static site is a folder, not the editor process:

```sh
gesso publish --out dist
```

`--out` is created if it is missing. If it already exists it must be empty or be a previous publish, and it must not overlap the data directory. One site in the database is enough. Several sites need `--site` (id or domain). `--base-url` (or `GESSO_SITE_URL`, for example `https://example.com`) sets canonical URLs, `sitemap.xml`, and `robots.txt`. Without it, gesso uses the site's `base_url` setting, then `https://{domain}`. `--pretty` indents the HTML. `--data-dir` is the same flag as the server.

The folder contains one `index.html` per published page, inline CSS, `sitemap.xml`, `robots.txt`, and the media files those pages use. Collection lists expand to published items. The HTML has no editor scripts. Do not reverse-proxy the editor port as the public site. Serve `dist/` from a file host or CDN.
