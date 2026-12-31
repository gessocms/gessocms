+++
title = "Send the site to a host"
description = "Gesso stays where you write. The finished pages go to Cloudflare, Netlify, a bucket or your own build."
weight = 55
[extra]
picture = "The screen Deploy with the hosts that Gesso can send the site to"
caption = "Deploy now sends only the files that changed."
group = "The server"
+++

This is the way onto the internet without a server. You need an account at a host, and a key that it gives you. Netlify and Cloudflare Pages are the usual choice for a first site.

| | At the host |
| --- | --- |
| Pages, posts, pictures and films | Work, also while your computer is off. |
| Search on the site | Works. |
| Forms, counted visits | Need Gesso where visitors can reach it. From a computer at home they do not work. Write a mail address or a phone number on the page instead. |
| Preview links for others | Need Gesso where others can reach it. |
| Changes at a planned time | Go out only while Gesso runs. |

If you need these, [put Gesso on a server](@/run/internet.md). You can do that later and take everything along.

1. **Open Settings, then Site**
   **Deploy** is the last part. Choose the host there.
2. **Enter what it asks for**
   The table below says what you need from each host.

<!-- picture -->

3. **Choose Deploy now**
   The card shows how many files are left.
4. **Turn on Deploy whenever the live site changes**
   From then on, publishing is enough.

## What each host needs

| Host | What you enter | Limits of the host |
| --- | --- | --- |
| **Cloudflare Pages** | API token with the permission *Cloudflare Pages: Edit*, account ID, project name | 25 MiB per file. 20,000 files, or what your plan allows. 2,000 redirects. |
| **Cloudflare Workers** | API token with the permission *Workers Scripts: Edit*, account ID, name of the Worker. For large files an R2 bucket with an access key and a secret key | 25 MiB per file, larger ones go to the bucket. 20,000 files on the free plan, 100,000 on paid ones. 2,000 redirects. |
| **Netlify** | Personal access token, project ID | 54,000 files in one folder. |
| **S3 or R2** | Endpoint, bucket, region, access key, secret key, optional folder | None that a site reaches. |
| **Webhook** | HTTPS address, optional bearer token | Your build decides (Vercel, GitHub Actions, custom CI). |

Gesso adds no limit of its own. If a site is over one of these, the message names the limit and the file.

Files that left the site are removed from the bucket. With a folder set, that folder belongs to Gesso and everything else in it is removed. Without one, Gesso only removes files it sent itself. Images are sent with a one year cache lifetime because their names change with their content. Pages are always checked again.

Private and metadata IP addresses are refused for the S3 endpoint and the webhook.

A saved token or key belongs to the server that it was entered for. If you change the address to another server, enter it again.

Owners set up hosts under **Settings → Site → Deploy**. Tokens are encrypted like every other [saved secret](@/run/security.md#secrets-at-rest). **Deploy now** sends the published site. **Deploy whenever the live site changes** does it by itself after each update that changed a file. When it is off, the card of the host and the message after publishing say that the host still has the previous version.

A deploy sends only files the host does not have yet, several at a time, and shows how many are left. Busy hosts and broken connections are retried. When something fails, the card says what to check. A deploy that was interrupted by a restart is reported as failed, and the next one carries on from the files that did arrive.

An automatic deploy reads only files that may have changed since the last one, and those that the last one sent. **Deploy now** compares the content of every file with what the host has, and so does an automatic deploy after a restart of Gesso and once a day. On a Windows server, and on a disk that does not keep when a file last changed, such as exFAT, every deploy does.

## Cloudflare Workers

The Worker serves the site from Cloudflare's network as static files, and sends large files from R2. Gesso writes the Worker; there is nothing to build.

1. In Cloudflare, make an API token with the permission *Workers Scripts: Edit* for your account.
2. If the site has films or files over 25 MiB, make an R2 bucket for them, and an R2 API token with *Object Read & Write* for that bucket. Leave the bucket private: visitors get the files through the Worker, at the same addresses as before. They can skip around in a film.
3. Enter it all under **Settings → Site → Deploy** at **Cloudflare Workers** and choose **Deploy now**.
4. In Cloudflare, give the Worker an address under **Domains & Routes**. Gesso does not touch your domains. Then enter that address as the public address under **Settings → Site**.

Forms and page views do not run on Cloudflare. The pages send them to the address of the editor (`GESSO_ORIGIN`), so visitors have to be able to reach that server, and Gesso accepts page views only from the public address in the settings. Search on the site is a file and needs nothing.

When a site does not fit, the deploy stops before anything changes and says what is in the way: the file that is too large and that a bucket would take it, how many files there are and how many the plan allows, or that the pages load things from more other services than fit into one rule. Of old addresses, the newest 2,000 are sent.

The webhook address is stored encrypted and shown as the host and its last four characters. Leave the field as it is to keep the address, or enter a whole new one.

## Upload the folder yourself

You can also write a separate folder:

```sh
gesso publish --out dist
```

`--out` is created if it is missing. If it already exists it must be empty or be a previous publish, and it must not overlap the data directory. One site in the database is enough. Several sites need `--site` (id or domain). `--base-url` (for example `https://example.com`) sets canonical URLs, `sitemap.xml`, and `robots.txt`. Without it, gesso uses the public address from **Settings**, then `GESSO_SITE_URL`, then the domain of the site. With none of these it leaves out canonical links and the sitemap. `--pretty` indents the HTML. `--data-dir` is the same flag as the server.

The folder contains one `index.html` per published page, inline CSS, `sitemap.xml`, `robots.txt`, `404.html`, used media, stored web fonts, `_headers` with the site's security policy, `_redirects` plus a small redirect page per old address when there are any, and `.br` and `.gz` copies of text files. `404.html` has the colors, fonts, header and footer of the site. Content type lists expand to published items. The design (colors, fonts, menu, header and footer) and enabled first-party extensions are applied at export. Serve `dist/` from a file host, a CDN or [your own web server](@/run/proxy.md#serve-the-finished-folder).

A published page has no script, unless something on it needs one:

- **Search**, on pages that have this block.
- **Find a location**, on pages that have this block.
- **Light and dark**, on every page, when visitors may choose.
- **Count visits**, on every page, when you turn it on under **Statistics**.
- **Count with another service**, on every page, when you choose one there. Its script comes from the address of the service. The code for the head of every page can also hold the script of such a service.
- **Scripts of other services**, on every page, when an owner [names their hosts](@/build/outside-code.md) and puts one into the code for the head. No other script gets into that code.

The CSP in `_headers` allows these scripts and no others. Forms, films, maps, menus and folded texts work without one.

Every page marks its own content with one `<main>` landmark for screen readers. When the site has a header, the first press of the Tab key shows a link that skips it, in the language of the site.

To send the site to Cloudflare Pages, Cloudflare Workers, Netlify, S3/R2 or a webhook, use **Settings → Site → Deploy**. See [What each host needs](#what-each-host-needs). Hosted forms and opt-in analytics POST to the running process, not to the static files.

Upload the `gesso publish` folder. `_redirects` and `_headers` in that folder are for hosts that implement the Netlify-style format (Cloudflare Pages included). Other CDNs need equivalent 301 rules and response headers.

The files of the media library are named after their content. `_headers` also gives each linked document the name it has in the library, so a visitor saves `Price list.docx` and not a row of digits. It holds up to 90 of these rules, as hosts limit how many they read. A server that does not read the file, such as nginx, Caddy or an S3 bucket, offers the document under its long name. Cloudflare Pages takes no file above 25 MiB; put larger videos on another host.

## Hosts for Gesso itself

Files for Railway, Render, Fly, Coolify and CasaOS are in [`deploy/`](https://github.com/gessocms/gessocms/tree/main/deploy) too, written from the documentation of each host. Read the notes there first, about addresses, disks and rights.

## If it went wrong

- **The deploy failed.** The card says what to check: the token, its rights, the name of the project or a limit of the host.
- **Forms do not work.** They need the Gesso that you write in, and it has to be running and reachable.
- **Visitors still see the old version.** Look whether **Deploy whenever the live site changes** is on. If not, choose **Deploy now**.
