+++
title = "Read content through the API"
description = "What is published can be read as JSON, over REST or GraphQL, without a key."
weight = 66
[extra]
group = "Most asked for"
+++

1. **Ask for the content types of the site**

```sh
curl -sS 'https://www.example.com/api/v1/collections'
```

2. **Ask for the posts**
   `posts` is the address of the content type.

<div class="ask">

```sh,name=Ask
curl -sS 'https://www.example.com/api/v1/collections/posts/items?limit=2&sort=-publishedAt'
```

</div>

```json,name=Answer
{
  "data": [
    {
      "id": "01MAS70VERRCD0G35889YHYVMG",
      "slug": "price-list",
      "url": "/blog/price-list/",
      "publishedAt": 1798290042339,
      "updatedAt": 1798290042339,
      "data": { "title": "Price list", "price": 14 }
    }
  ],
  "page": { "limit": 2, "nextCursor": null, "total": 2 }
}
```

Here the second post is left out. `data` has the fields of your content type, and times are milliseconds since 1970.

3. **Ask for one of them**

```sh
curl -sS 'https://www.example.com/api/v1/collections/posts/items/opening-hours'
```

Only what visitors can see is in the answers. For drafts, use the [other API, which can write](@/build/write-api.md).

## Filter, sort and go on

| Parameter | What it does |
| --- | --- |
| `limit` | How many, 1 to 100. |
| `cursor` | The next part. Take `page.nextCursor` of the answer before, until it is `null`. |
| `sort` | A field, or `-` and a field for the other direction. |
| `filter[field][op]` | Only what fits. The operators are below. |
| `filter[author.name][op]` | A field of the author, not of the post. |
| `anyOf[1][field][op]` | One of several groups has to fit. |
| `expand` | Put the author or the cover itself into the answer, not only its id. |

```sh
curl -sSg 'https://www.example.com/api/v1/collections/posts/items?filter[price][gte]=10&expand=author'
```

### One or the other

Filters with the same number behind `anyOf` belong together. An entry is in the answer when everything in one of the groups fits. This finds the posts with one of two titles:

```sh
curl -sSg 'https://www.example.com/api/v1/collections/posts/items?anyOf[1][title]=Opening%20hours&anyOf[2][title]=Bread'
```

What stands behind `filter` has to fit as well, whichever group does.

## The same with GraphQL

```sh
curl -sS -H 'Content-Type: application/json' \
  -d '{ "query": "{ posts(first: 2) { items { slug data { title } } } }" }' \
  https://www.example.com/graphql
```

## If it went wrong

- **404 `not_found` for a content type.** Write its address and not its name. The first request lists them.
- **An entry is missing.** It is a draft. Publish it.
- **422 `validation`.** The answer says in `field` which part of the question is wrong.
- **429.** Wait as many seconds as `Retry-After` says, and keep answers: they come with an `ETag`.
- **404 for everything.** Several sites are in this database, and none has the name you asked. See [Which public site](#which-public-site).

Every path with its answer is in the [reference](@/build/api-reference.md). To try it in the editor, open **Settings**, then **Connections** and **Content API**.

## REST in detail

| Method | Path | Query | Body |
| --- | --- | --- | --- |
| `GET`/`HEAD` | `/api/v1/openapi.json` | none | The OpenAPI 3.1 document of the paths below. |
| `GET`/`HEAD` | `/api/v1/pages` | `limit` (1–100, default 20), `cursor` | `{ "data": [{ "slug", "url", "title", "publishedAt" }], "page": { "limit", "nextCursor", "total" } }` |
| `GET`/`HEAD` | `/api/v1/pages/{path}` | none | `{ "data": { "slug", "url", "title", "publishedAt", "seo", "tree" } }`. `{path}` is the address, for example `docs/setup`; `index` is the home page. |
| `GET`/`HEAD` | `/api/v1/collections` | none | `{ "data": [{ "slug", "name", "fields": [{ "key", "name", "type", "required", "filters", "sort", "expand", "collection"?, "options"? }] }] }` |
| `GET`/`HEAD` | `/api/v1/collections/{slug}/items` | `limit`, `cursor`, `sort`, `filter[…]`, `anyOf[…]`, `expand` | `{ "data": [{ "id", "slug", "url", "publishedAt", "updatedAt", "data" }], "page": { "limit", "nextCursor", "total" } }` |
| `GET`/`HEAD` | `/api/v1/collections/{slug}/items/{item}` | `expand` | `{ "data": { "id", "slug", "url", "publishedAt", "updatedAt", "data" } }` |

`url` is the public address, or `null` for an item without a page of its own. While the site has no public address it is a path. `publishedAt` is the day an item first went live, in Unix ms, and stays the same when the item is changed. `total` counts everything that matches, on all pages. A collection whose `public_api` setting is off answers 404 and is left out everywhere: in the list of collections, and behind a reference or a filter.

`sort` is `slug`, `updatedAt`, `publishedAt`, `position` (the order by hand) or the key of a field with `"sort": true`. Put `-` in front to turn it round. Of items with the same value, such as two that were published together, the one that was made last counts as the greater. A field called like one of the first four is `data.slug` and so on.

`filter[field]` compares for equality, `filter[field][op]` with another operator. `publishedAt` and `updatedAt` take `lt`, `lte`, `gt` and `gte` with a date or a time.

| Field type | Operators |
| --- | --- |
| `text`, `longtext`, `richtext`, `url`, `email`, `color` | `eq`, `ne`, `contains`, `empty`, `not_empty` |
| `number`, `date`, `datetime` | `eq`, `ne`, `lt`, `lte`, `gt`, `gte`, `empty`, `not_empty` |
| `bool`, `select`, `ref`, `multiref` | `eq`, `ne`, `empty`, `not_empty` |
| `image`, `file`, `gallery`, `repeater` | `empty`, `not_empty` |
| `json` | none |

A reference is compared with the slug or the id of an item. For a `multiref` or a `select` with several choices, `eq` means that the value is one of them.

`filter[author.name][op]` compares a field of the item that a `ref` or `multiref` leads to. It goes one step, and only to what is public: an author that is a draft matches nothing, and a collection that is not public counts as unknown. An item that refers to nothing matches no such filter, not even with `ne` or `empty`, which are about the author who is there. Of a `multiref`, one item has to fit. Two filters may be met by two different ones.

`anyOf[1][field][op]` puts filters into groups, with a number from 0 to 255. Everything in one of the groups has to fit, and everything in `filter`. There are no groups in groups.

To keep an answer quick, one request takes up to 8 filters, those in groups included, and up to 3 of them can be about another collection. More → 400. Every filter goes through the short values of a collection once. With 20,000 posts and 20,000 authors, three such filters took the database about 15 ms on a laptop.

`expand=author,cover,author.photo` puts items and files in the place of their ids, up to 10 fields. A reference becomes an item as above, an image becomes `{ "id", "url", "type", "alt", "width", "height", "sizes" }` and a file `{ "id", "url", "type", "name", "bytes" }`. What is not published or not public becomes `null`, or is left out of a list. Without `expand` you get ids.

On a site with [several languages](@/write/translate.md#what-the-list-says), pages and items also have `language` and `translations`, `[{ "language", "slug", "url" }]`, and both lists take `language=pt-BR`. Without it they hold all languages.

A `cursor` belongs to the order it came from: pass `nextCursor` back with the same `sort` and `filter`. A page of very long items ends before its `limit`, after about 4 MB of content, so go on while there is a `nextCursor`. Unknown query keys, fields or operators → 400. Writes → 405.

A `richtext` value is the HTML a published page shows, limited to the [allowed elements](@/build/editor-api.md#rich-text), whatever was stored before.

```sh
curl -sS 'http://localhost:4848/api/v1/pages'
curl -sS 'http://localhost:4848/api/v1/pages/index'
curl -sSg 'http://localhost:4848/api/v1/collections/posts/items?sort=-publishedAt&filter[author]=ida-holm&expand=author,cover'
curl -sS -H 'If-None-Match: "etag-from-previous-response"' \
  http://localhost:4848/api/v1/pages
```

## GraphQL in detail

`GET /graphql?query=&variables=&operationName=` or `POST /graphql` with `Content-Type: application/json` and `{ "query", "variables", "operationName" }`. Arrays (batches) are refused. Queries only. Introspection off unless `--graphql-introspection`. No playground.

Limits: query ≤ 8 KiB, POST body ≤ 32 KiB, depth 12 (16 with introspection), 300 selections, 30 aliases, 20 directives, cost 5000, at most 3 collection-scanning lists.

For collection slug `blog-posts` (fields `title`, `rank`):

```graphql
type Query {
  blogPosts(first: Int = 20, after: String, sort: ItemSort = SLUG_ASC,
            orderBy: BlogPostsOrder, filter: BlogPostsFilter): BlogPostsConnection!
  blogPostsItem(slug: String!): BlogPostsItem
  pages(first: Int = 20, after: String): PageConnection!
  page(slug: String!): Page
}
enum ItemSort { SLUG_ASC SLUG_DESC UPDATED_ASC UPDATED_DESC
                PUBLISHED_ASC PUBLISHED_DESC POSITION_ASC POSITION_DESC }
enum BlogPostsOrder { title_ASC title_DESC rank_ASC rank_DESC }
```

`page(slug: "index")` and `page(slug: "")` are the home page. `Page` has `slug`, `url`, `title`, `publishedAt`, `seo`, `tree`. An item has `id`, `slug`, `url`, `publishedAt`, `updatedAt` and `data` with its fields. Connections have `items`, `nextCursor`, `hasNextPage`, `totalCount`. `orderBy` sorts by a field and wins over `sort`.

Next to a field with ids stands one with what they lead to: `authorItem` for a `ref`, `tagsItems` for a `multiref`, `coverFile` for an image or file, `photosFiles` for a gallery. Filters have the operators of REST, for example `filter: { author: { eq: "ida-holm" } }`.

Inside `filter`, `anyOf` has the groups and `whereRelated` the fields of what an item refers to. The limits are those of REST, and the 3 filters about other collections count for all lists of a request together.

```graphql
{ posts(filter: {
    whereRelated: { author: { name: { eq: "Ida Holm" } } }
    anyOf: [{ title: { contains: "bread" } }, { tags: { eq: "news" } }]
}) { items { slug } } }
```

```graphql
{ posts(sort: PUBLISHED_DESC, first: 5) {
    totalCount
    items { url publishedAt data { title authorItem { url data { name } } coverFile { url alt } } }
} }
```

```sh
curl -sS -H 'Content-Type: application/json' \
  -d '{"query":"{ pages { items { slug title } hasNextPage } page(slug:\"index\") { title } }"}' \
  http://localhost:4848/graphql
```

One request reads up to 8 MB of content, over all its lists. A larger answer is an error that asks for fewer items at once.

GET GraphQL that succeeds is cached like REST. POST is `Cache-Control: no-store`.

## Which public site

`--public-site` / `GESSO_PUBLIC_SITE` (id or domain). Else `Host` matched to a site domain. Else the only site in the database. Otherwise 404.
