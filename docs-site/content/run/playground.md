+++
title = "Run the public playground"
description = "A locked-down Gesso site that anyone can try in the browser, with no account and no uploads."
weight = 63
[extra]
group = "The server"
+++

`gesso --playground` is one site for the public playground (playground.gessocms.com). Each visitor gets their own process. There is no sign-up. The first page is the editor of a starter, already signed in.

<!-- keeps running -->
```sh
gesso --playground --data-dir ./playground --origin https://playground.gessocms.com --rp-id playground.gessocms.com
```

- **Off by default.** `--demo` and `--playground` cannot be used together.
- **Uploads are refused.** Pictures already in the starter's library can still be chosen.
- **No custom HTML, scripts or embeds.** No mail, webhooks, deploys, AI, API keys, MCP, or people settings.
- **Forms still take answers**, which stay in the inbox. Nothing is sent out.
- **Public pages are `noindex`**, marked as a playground, and take no password fields.
- **Idle for an hour, or two hours at most**, then the process ends. A new visit is a new site.
- **The starter** is `local-business` unless you set `--playground-starter`.

How to put it on Cloudflare is in [`deploy/playground/README.md`](https://github.com/gessocms/gessocms/blob/main/deploy/playground/README.md).

The in-process public demo (`gesso --demo`) is a different programme: many copies in one process, and it still takes small pictures. See [Run a public demo](@/run/demo.md).
