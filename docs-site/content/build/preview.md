+++
title = "Show drafts on your own front end"
description = "Let people see a draft on a website of your own before it is online, with a link that ends by itself and can be withdrawn."
weight = 80
[extra]
group = "Programs"
+++

This is for a website that you built yourself and that reads its content [through the API](@/build/content-api.md). Without it, a preview link shows the draft as Gesso would, which is not how your website looks.

1. **Build one page that shows a draft**
   It gets a `token` and mostly a `path`, asks Gesso for the draft, and shows it like something that is online. With Astro and the client of [A site with Astro](@/build/astro.md), that is `src/pages/preview.astro`:

```astro
---
import { gesso } from '../gesso';
import Event from '../components/Event.astro';

export const prerender = false;

const { searchParams } = Astro.url;
const draft = await gesso
  .preview(searchParams.get('token') ?? '', { path: searchParams.get('path') })
  .catch((cause) => {
    if (cause.status === 403) return undefined;
    throw cause;
  });
Astro.response.headers.set('Cache-Control', 'private, no-store');
Astro.response.headers.set('Referrer-Policy', 'no-referrer');
Astro.response.headers.set('X-Robots-Tag', 'noindex');
if (draft?.type !== 'item' || draft.collection !== 'events') {
  return new Response('This preview has ended.', { status: 404 });
}
---
<Event event={draft.item} />
```

2. **Tell Gesso where that page is**
   Under **Settings → Connections → API keys**, at **Drafts on your own front end**. You need the right to change settings. The address begins with `https`. Only `http://localhost` works without.
3. **Share a draft**
   Open a page or an entry and choose **Share a preview** in its menu. The link to your website stands above the one to Gesso, and both are one link: withdraw it, and neither shows anything.

## What your page gets

| In the address | What it is |
| --- | --- |
| `token` | The secret of the link. Whoever has it can see the draft. |
| `path` | Where the draft would be, such as `blog/bread`. It is missing when the content type has no pages in Gesso. |

Ask with any program like this. The token goes into a header, so that it is not in the logs of addresses:

<!-- not run: the token comes from a link that somebody makes; crates/gesso-server/src/api_rest/preview_tests.rs asks the same -->
```sh
curl "$GESSO_URL/api/v1/preview?path=blog/bread" -H "X-Gesso-Preview: $TOKEN"
```

```json
{
  "data": {
    "type": "item",
    "path": "/blog/bread/",
    "expiresAt": 1798714800000,
    "collection": "posts",
    "item": { "id": "01K…", "slug": "bread", "data": { "title": "Bread" } }
  }
}
```

`item` or `page` has the same shape as [what is published](@/build/api-reference.md), so the same code can show it. `expand` works too, and puts in what is online of the other entries.

## Who sees what

- A link to one page or entry shows that draft and nothing else. A link to the whole site shows the draft at each `path`.
- It works for 1 to 90 days, and ends sooner when somebody withdraws it, or when the person who made it may not share that draft any more. Gesso looks at this for each request.
- The answer says what the draft says now. It is never kept: tell your own cache the same, as the page above does.
- Lists and everything else on your website still show what is online.
- A link with a password only works in Gesso, which asks for it.
- Ask from your server. A browser on another address is not allowed to send the header.
- **Settings → Activity** says who made a link, who withdrew it, and who changed the address.

## If it went wrong

- **403.** The link has ended, was withdrawn or has a password. Make a new one.
- **404.** The draft is in the trash or has another address now, or its content type is [kept out of the API](@/build/content-types.md).
