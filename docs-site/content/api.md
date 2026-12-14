+++
title = "API"
description = "Public read-only REST and GraphQL for published pages and collections."
+++

The public content API is read-only and unauthenticated. It serves **published** pages and items only. Drafts never appear. REST is under `/api/v1`. GraphQL is `GET` or `POST` `/graphql` (queries only; no mutations or subscriptions).

Both are rate-limited per IP, separate from the editor limiter. Responses send `ETag` and `Cache-Control: public, max-age=60`. `If-None-Match` can return `304`. CORS is `*` without credentials.

## Which site

`--public-site` (or `GESSO_PUBLIC_SITE`) picks a site by id or domain. Otherwise the `Host` header is matched to a site domain, and if the database has exactly one site, that site is used. Anything else is `404`.

## REST

| Method | Path | |
| --- | --- | --- |
| `GET` | `/api/v1/pages` | Published pages. `limit` and `cursor` paginate. |
| `GET` | `/api/v1/pages/{slug}` | One page. `{slug}` of `index` is the home page (published slug `""`). |
| `GET` | `/api/v1/collections` | Collection names, slugs, and field types. |
| `GET` | `/api/v1/collections/{slug}/items` | Published items. `limit`, `cursor`, `sort`, and field filters. |
| `GET` | `/api/v1/collections/{slug}/items/{item}` | One published item. |

Unknown `/api/v1/…` paths are `404`. Writes are refused.

## GraphQL

`GET /graphql?query=` or `POST /graphql` with a JSON body `{ "query", "variables", "operationName" }`. Batched arrays are refused. Introspection is off unless you pass `--graphql-introspection`.

For a collection whose slug is `blog-posts`, the query root includes `blogPosts`, `blogPostsItem`, `pages`, and `page(slug:)`. Collection types follow the fields you defined. Every resolver reads the published snapshot.

The **editor** API under `/api/editor/…` is separate. It needs a session cookie and, for writes, a CSRF token (`x-csrf-token` matching the `gesso_csrf` cookie). Viewers may read; only owners and editors may write. `/api/auth/…` is passkey register, login, and session. `/healthz` is unauthenticated and returns `ok`.

Collection fields in the editor:

| Method | Path | |
| --- | --- | --- |
| `POST` | `/api/editor/collections/{id}/fields` | Add a field. Body: `name`, optional `key`, `type`, `required`, `position`. Omit `key` to derive it from `name`. Default type is `text`. |
| `PATCH` | `/api/editor/fields/{id}` | Edit `name`, `key`, `type`, `required`, and/or `position`. |
| `DELETE` | `/api/editor/fields/{id}` | Remove the field and delete that key from every item. |

Changing `type` or `key` while the collection has items returns `409` (`cannot change type or key while items exist`). Duplicate keys return `409`. Invalid bodies return `422`. Writes without a CSRF token return `403`.
