+++
title = "Management API"
description = "Read drafts, write and publish from your own programs, with a key that can do no more than you allow."
+++

A program can work with your site over `/api/v1/manage`: read drafts, write them, publish, upload files, and change content types. It needs a key. What is already online can be read without one, through the [public API](@/api.md#public-content-api).

Every path, body and answer is in the [Management API reference](@/management-api-reference.md). Two tools are made for it: the [command line](@/command-line.md) and a [client for TypeScript](#typescript). [A site with Astro](@/astro.md) uses all of it once.

## Make a key

1. Open **Settings → Connections → API keys** and choose **Make an API key**.
2. Give it the name of the program, so that you know later what it is for.
3. Choose which content types it is for, and what it may do.
4. Choose when it ends.
5. Copy the key. Gesso keeps only a hash of it and cannot show it again.

| Scope | What it allows |
| --- | --- |
| `content:read` | Read pages and items with their drafts and versions. |
| `content:write` | Create and change drafts, and move to the trash what was never online. |
| `content:publish` | Publish, unpublish and schedule. |
| `media:read` | List files. |
| `media:write` | Upload, describe and delete files. |
| `schema:read` | Read content types and their fields. |
| `schema:write` | Create, change and delete content types and fields. |
| `forms:read` | Read forms and what people sent. |
| `site:read` | Read the menu, redirects and how publishing goes. |
| `site:write` | Change the menu and redirects. |

A key belongs to the person who made it. It never does more than its scopes and never more than this person may do at that moment: when somebody becomes a viewer or leaves, their keys lose those rights at once. If the site asks for [approval](@/governance.md) before publishing, that holds for a key as well. The checks, versions and webhooks are those of the editor, and **Activity** names the key next to the person.

A key that is only for some content types cannot read or write pages, the menu, forms or files.

Whoever has a key can use it. Keep it in the environment of a server or in the secrets of your build, never in code that a browser loads. If one got out, delete it on the same screen: it stops working at once. Every key begins with `gso_`, so that programs that look for secrets recognise it.

## A first request

```sh
export GESSO_KEY=gso_…
curl -sS -H "Authorization: Bearer $GESSO_KEY" https://www.example.com/api/v1/manage
```

The answer names the key, its person, what it may do now, and the site. Cookies are not looked at here, and no `x-csrf-token` is needed. Everything is JSON, except an upload, which is a form with one `file`.

An item is made as a draft and goes online with a request of its own:

```sh
curl -sS -H "Authorization: Bearer $GESSO_KEY" -H 'Content-Type: application/json' \
  -d '{ "slug": "first", "data": { "title": "First" } }' \
  https://www.example.com/api/v1/manage/collections/posts/items

curl -sS -X POST -H "Authorization: Bearer $GESSO_KEY" \
  https://www.example.com/api/v1/manage/collections/posts/items/first/publish
```

An item can be named by its id or its slug. So can a page, with `%2F` for the slashes in an address: `pages/docs%2Fsetup`. `pages/index` is the home page.

A page is made of blocks. Send its whole `content` as you read it, or only `changes`, each about the `id` of a block. One request changes one of these: title and address, `seo`, `changes`, or `content`.

## Do not overwrite others

Every page and item has a `revision`, which goes up with each change. A read also has it as `ETag`. Send it with your write as `If-Match: "7"`. If somebody was faster, nothing is written, and the answer is **412** with the code `changed` and the revision that is there now. Read again, and decide. That is also the answer when several writes with the same revision arrive at once: one of them is written.

Without `If-Match` the change goes on top of what is there. For an item, fields that you leave out stay as they are.

## Send it again safely

When a connection breaks, you cannot know whether a write arrived. Give it a name of your own: `Idempotency-Key`, up to 200 characters, new for every write. If you send the same request with the same name again within 24 hours, Gesso does nothing twice and gives the first answer, with the header `Idempotent-Replayed: true`.

| Code | What it means |
| --- | --- |
| `key_reused` (422) | This name was used for a different request. |
| `in_progress` (409) | The first one is still on its way. Wait, then ask again. |
| `outcome_unknown` (409) | The server stopped in the middle. Look whether it was done. |
| `done_before` (409) | It was done, and its answer was too long to keep. Read what is there. |

An upload needs none: the same file again gives the one that is there. A refused request is not kept, so you can correct it and use the name again. Gesso keeps up to 4 MB of answers for each key and forgets the oldest ones first; after that, a repeated request still does nothing twice, and says so with the code `done_before` instead of the first answer.

## Lists

`limit` is 1 to 100. While `page.nextCursor` is not `null`, send it as `cursor` for the next part. Items can be filtered and sorted like in the [public API](@/api.md#rest), and `state` finds only drafts, or only what is online.

## When something is refused

Errors are `application/problem+json`, as RFC 9457 describes it:

```json
{
  "type": "about:blank",
  "title": "Forbidden",
  "status": 403,
  "code": "scope",
  "detail": "This key does not have the scope content:publish.",
  "scope": "content:publish"
}
```

Decide by `code`, which stays the same. `detail` is a sentence for people and may change. `field` names the key of the body it is about, and `problems` lists all of them when several values are wrong.

A key can read 3000 times and write 300 times in a minute, with some room for more at once. After that the answer is **429**, and `Retry-After` says how many seconds to wait. Use one key for each program, and one does not slow down another.

While a site is [closed to changes](@/publish.md#close-the-site-for-a-while), reading goes on and everything that writes gets **503** with the code `read_only`. Nothing was changed, so send it again later.

## TypeScript

`@gessocms/client` is a small client for Node 20 or later, Deno, Bun and browsers. It has no dependencies, and its licence is MIT, so it can go into any project. [`gesso types`](@/command-line.md#types) writes the types of your content types:

```ts
import { createClient, GessoError } from '@gessocms/client';
import type { Content } from './content.js';

const gesso = createClient<Content>({
  url: 'https://www.example.com',
  key: process.env.GESSO_KEY, // only on a server
});

// What is online. Needs no key.
const { data } = await gesso.items('posts', {
  filter: { price: { gte: 10 } },
  sort: '-publishedAt',
  expand: ['author'],
});
data[0].data.author?.data.title;

// Drafts, with the key.
const posts = gesso.manage.items('posts');
const draft = await posts.create({ slug: 'second', data: { title: 'Second' } });
try {
  await posts.change(draft.id, { data: { price: 12 } }, { revision: draft.revision });
  await posts.publish(draft.id);
} catch (cause) {
  if (cause instanceof GessoError && cause.code === 'changed') {
    // Somebody else changed it in the meantime.
  } else throw cause;
}

for await (const page of gesso.manage.pages.all()) console.log(page.slug, page.state);
```

It gives every write an `Idempotency-Key`, and when the site is busy it waits and asks again. What is not there is `undefined`; every other refusal is a `GessoError` with `status`, `code` and the whole `problem`.

The package is not on npm yet. Until then, build it from [`packages/client`](https://github.com/gessocms/gessocms/tree/main/packages/client): `npm install && npm pack` makes a file that `npm install ./gessocms-client-0.0.1.tgz` takes.

## Hear about changes

Do not ask again and again whether something changed. A [webhook](@/integrations.md#webhooks) tells your program when a page or an item goes online or offline, with a signature that you check. To start a build of another website, choose `item.published`, `item.unpublished`, `page.published` and `page.unpublished`.

`GET /status` with `site:read` says whether the files of the site have what was published last: `state` is `ok`, `building`, `failed`, or `no_site` before the first publish. A publish answers the same for itself: `url` is where visitors find it, and `siteError` says why they do not see it yet.
