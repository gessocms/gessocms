+++
title = "API"
description = "Public REST and GraphQL. Not shipped yet."
+++

<span class="planned">Coming soon.</span> The public content API is part of issue #12 (not merged yet). The plan is read-only REST (`/api/v1/pages/:slug`, `/api/v1/collections/:slug/items`) and GraphQL (`/graphql`), generated from the collections schema, with pagination and filtering. Drafts stay out. It should be rate-limited.

What exists today is the **editor** API under `/api/editor/…` (sites, pages, collections, items, media). It needs a session cookie and, for writes, a CSRF token. That is for the editor, not for a public headless client.

`/api/auth/…` is passkey register, login, and session. `/healthz` is unauthenticated and returns `ok`.
