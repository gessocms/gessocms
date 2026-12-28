+++
title = "Write through the API"
description = "Make a key that can do only what you allow, then read drafts, write and publish from a program."
weight = 77
[extra]
picture = "A new API key, with what it may do"
caption = "Give a key only the rights that it needs."
group = "Programs"
+++

1. **Make a key**
   Open **Settings**, then **Connections** and **API keys**. Choose what the key may do and when it ends.

<!-- picture -->

2. **Try it**

```sh
export GESSO_KEY=gso_…
curl -sS -H "Authorization: Bearer $GESSO_KEY" https://www.example.com/api/v1/manage
```

3. **Make a draft**

```sh
curl -sS -H "Authorization: Bearer $GESSO_KEY" -H 'Content-Type: application/json' \
  -d '{ "slug": "first", "data": { "title": "First" } }' \
  https://www.example.com/api/v1/manage/collections/posts/items
```

4. **Publish it**

```sh
curl -sS -X POST -H "Authorization: Bearer $GESSO_KEY" \
  https://www.example.com/api/v1/manage/collections/posts/items/first/publish
```

## If it went wrong

- **401.** The key is wrong, over or deleted.
- **403 `scope`.** The answer names the right that the key does not have. Make another key.
- **403 `approval_required`.** The site asks for [approval](@/run/approval.md). That holds for keys too.
- **412 `changed`.** Somebody else was faster. Read the entry again.
- **The key got out.** Delete it on the same screen. It stops working at once.

Every path is in the [reference](@/build/write-api-reference.md).

## What a key may do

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
| `site:design` | Bring another design with [`gesso promote`](@/build/staging.md). It waits in a release until somebody publishes it. |

A key belongs to the person who made it. It never does more than its scopes and never more than this person may do at that moment: when somebody becomes a viewer or leaves, their keys lose those rights at once. If the site asks for [approval](@/run/roles.md) before publishing, that holds for a key as well. The checks, versions and webhooks are those of the editor, and **Activity** names the key next to the person.

A key that is only for some content types cannot read or write pages, the menu, forms or files.

Whoever has a key can use it. Keep it in the environment of a server or in the secrets of your build, never in code that a browser loads. If one got out, delete it on the same screen: it stops working at once. Every key begins with `gso_`, so that programs that look for secrets recognise it.

## Name an item or a page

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

`limit` is 1 to 100. While `page.nextCursor` is not `null`, send it as `cursor` for the next part. Items can be filtered and sorted like in the [public API](@/build/content-api.md#rest-in-detail), and `state` finds only drafts, or only what is online.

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

While a site is [closed to changes](@/run/close.md#what-the-switches-do), reading goes on and everything that writes gets **503** with the code `read_only`. Nothing was changed, so send it again later.

## TypeScript

`@gessocms/client` is a small client for Node 20 or later, Deno, Bun and browsers. It has no dependencies, and its licence is MIT, so it can go into any project. [`gesso types`](@/build/command-line.md#types) writes the types of your content types:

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
