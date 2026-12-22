+++
title = "Publish"
description = "Publish a page in the editor, then write a static folder with gesso publish."
+++

Publishing a page copies its current draft (slug, title, tree, SEO) into a snapshot. Later edits stay on the draft until you publish again. Visitors and the public API only see the snapshot. Unpublishing clears it. The draft is kept.

In the editor, select **Publish**, review the checklist and confirm publication for the open page. Owners and editors can use it. Viewers see it disabled. The button waits until pending saves have finished, and it refuses to publish while the last save failed. A published page keeps **Publish changes** (publish the draft again) and **Unpublish**.

Publishing a page (and due scheduled publishes) also rebuilds the managed public directory (`{data_dir}/public`, or `--public-dir`). Gesso serves that folder at `/` while `/editor/` and `/api/` stay available. Until `index.html` exists, `/` redirects to `/editor/`. Owners and editors can download the same files as **Download static site (.zip)** under **Site settings**.

You can still write a separate folder:

```sh
gesso publish --out dist
```

`--out` is created if it is missing. If it already exists it must be empty or be a previous publish, and it must not overlap the data directory. One site in the database is enough. Several sites need `--site` (id or domain). `--base-url` (or `GESSO_SITE_URL`, for example `https://example.com`) sets canonical URLs, `sitemap.xml`, and `robots.txt`. Without it, gesso uses the site's `base_url` setting, then `https://{domain}`. `--pretty` indents the HTML. `--data-dir` is the same flag as the server.

The folder contains one `index.html` per published page, inline CSS, `sitemap.xml`, `robots.txt`, `404.html`, used media, stored web fonts, `_headers` with the site's security policy, `_redirects` when old slugs are set, and `.br` and `.gz` copies of text files. Collection lists expand to published items. Appearance (theme, nav, header/footer) and enabled first-party extensions are applied at export. The HTML has no editor scripts. It has no scripts at all unless you turn on measurements or add an analytics service. Do not reverse-proxy the editor port as the public site. Serve `dist/` from a file host or CDN.

A scheduled or approved publish updates the snapshot and rebuilds the managed public directory. Use **Site settings → Deploy now** or auto-deploy on publish to push that folder to Cloudflare Pages, Netlify, S3/R2, or a webhook. Hosted forms and opt-in analytics POST to the running process, not to the static files.

## Search and social previews

Choose **SEO** in the page editor, or open **Analytics → SEO** and choose a page. Set an SEO title to change the browser title without renaming the page. Leave it blank to use the page title. The social title and description fall back to the search fields. Provide an absolute public image URL for the social card. Gesso exports Open Graph and Twitter card metadata from these settings. The editor previews approximate how a link might appear. External images are represented by their hostname to keep the editor from contacting third parties.

Choose **Save SEO draft** before leaving the panel. **Edit page** opens the page for publishing. Publish the draft and run the static export again, then deploy the resulting folder. Saving these settings alone leaves the last published version intact.

## Canonicals and the sitemap

Leave **Canonical URL** blank to use the page's public URL. The preview uses the site settings. If you override the origin with `--base-url`, check the final HTML using that origin. Enter an absolute HTTP or HTTPS URL to identify another preferred copy. Each export rebuilds `sitemap.xml` from the published snapshots, skipping pages that point to another canonical URL and pages marked **Ask search engines to exclude this page**. The exclusion option emits `noindex,nofollow`. The page remains publicly accessible.

## Redirect old links

On the destination page, enter up to 25 former slugs under **Old page slugs**, one per line. For example, enter `old-studio` to send visitors from `/old-studio/` to the current page. Use a single lowercase segment with letters, digits and internal hyphens. Gesso rejects reserved names and conflicts with other pages or redirects. A source cannot redirect to itself.

The export writes forced 301 rules in `_redirects` for compatible hosts and a script-free HTML refresh with a link in each old folder. On hosts that ignore `_redirects`, configure the server or CDN separately if you need an HTTP 301 response. Verify the deployed response with `curl -I https://example.com/old-studio/`. Removing a redirect requires publishing the destination again and replacing the deployed export, including removal of obsolete files.
