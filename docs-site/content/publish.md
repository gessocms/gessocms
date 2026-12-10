+++
title = "Publish"
description = "Static HTML output. Not shipped yet."
+++

<span class="planned">Coming soon.</span> Publish is meant to render each page's node tree to HTML and CSS, write a folder (`gesso publish --out dist`), and include a sitemap plus responsive image `srcset` from media variants. Collection lists expand to published items at publish time. The output should have no editor scripts.

Until that lands, running `gesso` is the site. Do not reverse-proxy the editor port as if it were the public site.

The renderer already lives in `gesso-render` (page tree → HTML/CSS). The `gesso publish` command and wiring it to the database are part of issue #12.
