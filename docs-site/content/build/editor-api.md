+++
title = "The API of the editor"
description = "The paths that the editor itself uses, for people who work on Gesso."
weight = 82
[extra]
group = "Programs"
+++

These paths can change with every version. For your own programs use the [public API for reading](@/build/content-api.md) and the [one for writing](@/build/write-api.md): they stay as they are.

## Conventions

**Errors** (JSON): `{ "error": "<code>", "message": "<text>" }`. Field problems add `"field"`. Common `error` values: `unauthorized`, `forbidden`, `not_found`, `bad_request`, `validation`, `conflict`, `rate_limited`, `payload_too_large`, `unsupported_media_type`, `busy`, `unavailable`, `internal`, `provider`, `method_not_allowed`, `approval_required`, `in_use`, `needs_design`.

**IDs** are ULID text. **Slugs** are `[a-z0-9-]`, max 64 bytes, no leading/trailing hyphen. The address of a page is one to six of them, like `docs/setup`, max 200 bytes. The home page slug is `""`; public REST uses `index` for that page.

**Account.** Tabs of a browser share one sign-in. A write may carry the header `x-gesso-user` with the id of the account it was made for (`id` of `/api/auth/me`). If another account is signed in by the time it arrives, nothing is changed: **409** `other_account`. The editor sends it with every write. Signing out ignores it. A request with the header `x-gesso-in-use: 1` counts as use of the session; without it, a session ends after the time without use. The editor sends it when somebody types, clicks or scrolls, at most once a minute.

**CSRF.** Unsafe methods need `Origin` matching `Host` (when `Origin` is sent) and header `x-csrf-token` equal to cookie `gesso_csrf` (64 hex chars), except:

- `POST /graphql` — CSRF exempt (no cookies read).
- `POST /forms/{id}`, `POST /metrics/{site}` and everything under `/_preview/` — origin check only (anonymous).

The editor sets `gesso_csrf` on `GET /editor/`. Session cookie: `__Host-gesso_session`.

**Permissions.** `/api/editor/*` requires a session. Reading works for any role unless noted. Every mutation needs a named permission: `edit`, `comment`, `publish`, `approve`, `design`, `manageSchema`, `manageAppearance`, `delete`, `purge`, `manageTeam`, `manageSettings`, `messages` or `bypassApproval`. [Who may do what](@/run/roles.md#all-rights) lists which role holds which. An editor holds `design`, `manageSchema` and `manageAppearance` only when an owner [allows it](@/run/roles.md#may-change-the-design). A missing permission is **403** `forbidden`. For somebody whose [role](@/run/roles.md#roles-of-your-own) counts in a part of the site, everything outside is **403** `outside`, and lists leave it out. In the tables below, **owner** means `manageSettings` or `manageTeam`. Anyone signed in may mark their own notifications read and save their notification preferences.

**Approval.** If the site requires approval, a change to live content without it is **409** `approval_required`. See [Approval policy](#approval-policy).

**Rate limits.** Editor/auth: `--rate-limit-burst` / `--rate-limit-refill` (default 120 / 30 per IP). Published pages, media and hosted forms: `--site-rate-limit-*` (4000 / 1000), answered with an HTML page. Public `/api/v1` and `/graphql`: `--public-rate-limit-*` (60 / 10). `/healthz` and `GET /metrics` are unlimited. 429 includes `Retry-After`. What another website loads, a link from there, your own pages, and requests that do not say where they come from each have a share of their own. Another website that asks for anything under `/api/`, apart from the public API, gets **403** and is not counted. See [Other websites](@/run/security.md#other-websites).

**Busy.** 503 `busy` with `Retry-After` means that others kept the server busy for ten seconds. Nothing was changed, so send the same request again.

**Timeouts.** 30 s except AI prompts (75 s). Default body cap 1 MiB; media and import raise it on those routes.

## Authentication

Prefix: `/api/auth`. Unsafe methods need CSRF except as noted above. JSON bodies use `deny_unknown_fields`.

| Method | Path | Who | Body | Response |
| --- | --- | --- | --- | --- |
| `GET` | `/api/auth/status` | public | — | `{ "setupRequired", "setupTokenRequired"?, "user": { "id", "name", "role", "permissions" } \| null, "twoFactorSetup"?: { "name", "setUp", "signIn", "provider" }, "brush"?, "sso"?: { "label", "required" }, "newBrowser"? }`. `sso` is there when an identity provider is set up. `newBrowser` is `true` while there is a new browser to answer for. `twoFactorSetup` means: signed in, but without the second step the role needs. It says which ways lead on: `setUp` an authenticator app beside the password, `signIn` again with a passkey or with password and code, or sign in with the `provider` again. All `false`: only a reset link helps. `brush` is a number from 0 to 4095 worked out from the name of the first site, once there is one. It gives the brush on the sign-in page its shape. |
| `POST` | `/api/auth/setup` | public, empty DB | `{ "name", "email", "password", "setupToken"? }` | `{ "user", "recoveryKey" }` + session cookie. Password ≥ 15 characters. |
| `POST` | `/api/auth/setup/begin` | public, empty DB | `{ "name" }` | WebAuthn creation options (optional passkey setup) |
| `POST` | `/api/auth/setup/finish` | public | `{ "id", "clientDataJSON", "attestationObject" }` | `{ "user" }` + session cookie |
| `POST` | `/api/auth/login/begin` | public | empty JSON object not required | `{ "challenge", "rpId", "userVerification", "allowCredentials", "timeout" }` |
| `POST` | `/api/auth/login/finish` | public | `{ "id", "clientDataJSON", "authenticatorData", "signature" }` | `{ "user" }` + cookie |
| `POST` | `/api/auth/password/login` | public | `{ "email" \| "name", "password", "code"? }` | `{ "user" }` + cookie, or `{ "twoFactorRequired": true }` without a cookie: send the same request again with `code` (from the app, or a recovery code). |
| `POST` | `/api/auth/password/recover` | public | `{ "key", "password" }` | `{ "recoveryKey", "signInAs" }`. `key` is a recovery key or the key of a reset link. Does not sign in. |
| `POST` | `/api/auth/invite/accept` | public | `{ "token", "name", "email", "password" }` | `{ "user", "recoveryKey" }` + cookie |
| `POST` | `/api/auth/invite/look` | public | `{ "token" }` | `{ "site", "sender", "role", "design", "messages" }`: who invites to what. **404** when the invitation was used or is over |
| `POST` | `/api/auth/invite/begin` | public | `{ "token", "name" }` | creation options (optional passkey invite) |
| `POST` | `/api/auth/invite/finish` | public | same as setup finish | `{ "user" }` + cookie |
| `GET` | `/api/auth/me` | session | — | `{ "id", "name", "role", "permissions" }` |
| `POST` | `/api/auth/logout` | session | — | `{ "ok": true }`, cookie cleared |
| `POST` | `/api/auth/logout/others` | session | `{ "endConnections"? }` or nothing | `{ "ok": true }` |
| `POST` | `/api/auth/logout/everywhere` | session | `{ "endConnections"? }` or nothing | `{ "ok": true }`, cookie cleared |
| `GET` | `/api/auth/browsers` | session | — | `{ "browsers": [{ "id", "label", "at" }] }` that signed in for the first time and nobody answered for |
| `POST` | `/api/auth/browsers` | session | `{ "id", "mine" }` | `{ "ok": true }`. `"mine": false` ends the sessions of that browser, and disconnects AI apps and keys. |
| `GET` | `/api/auth/sessions/policy` | owner | — | `{ "idleMinutes", "longestMinutes" }` |
| `PUT` | `/api/auth/sessions/policy` | owner | `{ "idleMinutes", "longestMinutes" }` | The same. Ends sessions that are older or unused for longer, never your own. |
| `POST` | `/api/auth/users/{id}/logout` | owner | — | `{ "ended" }`, how many sessions. Disconnects AI apps and keys too. |
| `POST` | `/api/auth/sso/begin` | public | `{ "invite"? }`, `{ "reset"? }` or `{ "again": true }` | `{ "url" }` of the provider, and a cookie for the way back. `again` asks the provider to look at the person anew. 404 without a provider. |
| `GET` | `/api/auth/sso/callback` | public | — | Where the provider sends the browser. 303 to `/editor/`, with `?sso=<reason>` when it did not work. |
| `GET` | `/api/auth/sso/mine` | session | — | `{ "provider", "required", "connected", "email", "password", "passkeys", "canDisconnect" }` |
| `POST` | `/api/auth/sso/connect` | session | `{ "currentPassword" }` or `{ "assertion" }` | `{ "url" }` |
| `POST` | `/api/auth/sso/disconnect` | session | — | `{ "ok": true }`. 409 when it is the only way in. |
| `GET` | `/api/auth/sso` | owner | — | `{ "provider", "owners", "removed", "redirectUri" }`. `removed` lists people an owner removed and did not let in again, as `{ "id", "name", "email", "at", "ties" }`, also without a provider. `ties` names others with the same address or ID at a provider, as `{ "name", "how" }`. `how` is `account` for a member whose account opens with an ID of this person, `address` for a member with the same address, and `removed` for another removed person. `provider.connected` counts connected people, `provider.byGroup` those whose role came from a group. The client secret is never sent, `hasSecret` says whether there is one. |
| `PUT` | `/api/auth/sso` | owner | `{ "label", "issuer", "clientId", "clientSecret"?, "rules" }` | The same. Without `clientSecret` the stored one stays. `rules`: `create`, `newcomerRole`, `domains`, `matchEmail`, `secondStep`, `groups` as `[{ "group", "role" }]`, `groupsClaim`, `scopes`, `askAgainHours` (12; 0 for as long as other sessions). 422 names the `field`. |
| `DELETE` | `/api/auth/sso` | owner | — | The same. 409 while it is required. |
| `PUT` | `/api/auth/sso/required` | owner | `{ "required", "exempt" }` | The same. `exempt` lists the owners who can still use a password or passkey. 409 when nobody could get in without the provider. |
| `DELETE` | `/api/auth/sso/removed/{id}` | owner | — | The same. What was kept to recognize the person is deleted, so the provider can bring them back. |
| `GET` | `/api/auth/account` | session | — | `{ "name", "displayName", "email", "role", "passwordEnabled", "connections", "stoppedConnections", "keys", "devices", "sso"?: { "label", "connected" } }`. `connections` counts the AI apps and keys that work, `stoppedConnections` those that wait for two-step sign-in. A device has `seen`, its last use, and `method`: `password`, `passkey`, `sso`, or empty for older ones. |
| `POST` | `/api/auth/account` | session | `{ "name" }` | `{ "ok": true }` (display name) |
| `POST` | `/api/auth/devices/revoke` | session | `{ "id", "endConnections"? }` | `{ "ok": true }` |
| `POST` | `/api/auth/keys/rename` | session | `{ "id", "name" }` | `{ "ok": true }` |
| `POST` | `/api/auth/keys/verify` | session | `{ "id" }` (empty id = enroll begin when a passkey already exists) | WebAuthn options |
| `POST` | `/api/auth/keys/enroll` | session | `{ "name" }` | first-passkey creation options (password account, live session) |
| `POST` | `/api/auth/keys/remove` | session | `{ "id", "endConnections"? }` | drop last passkey when password sign-in remains |
| `POST` | `/api/auth/keys/change` | session | `{ "id", "name", "assertion", "endConnections"? }` | remove or enrollment challenge |
| `POST` | `/api/auth/keys/finish` | session | setup-finish body | `{ "ok": true }` |
| `GET` | `/api/auth/password` | session | — | `{ "enabled", "passkeys", "connections", "stoppedConnections" }` |
| `POST` | `/api/auth/password/begin` | session | — | WebAuthn assertion options |
| `POST` | `/api/auth/password` | session | `{ "assertion"?, "currentPassword"?, "password", "disable", "endConnections"? }` | `{ "recoveryKey" }` when setting. Assertion or current password required. Cannot disable with zero passkeys. |
| `GET` | `/api/auth/two-factor` | session | — | `{ "enabled", "codesLeft", "required", "password", "connections", "stoppedConnections" }` |
| `POST` | `/api/auth/two-factor/begin` | session | `{ "currentPassword" }` | `{ "secret", "uri", "qr": { "size", "path" } }`. `path` is SVG path data. |
| `POST` | `/api/auth/two-factor/enable` | session | `{ "code", "endConnections"? }` | `{ "recoveryCodes" }`, shown once. Signs out other sessions. |
| `POST` | `/api/auth/two-factor/codes` | session | `{ "currentPassword", "code" }` | `{ "recoveryCodes" }`, replaces the old ones |
| `POST` | `/api/auth/two-factor/disable` | session | `{ "currentPassword", "code" }` | `{ "ok": true }`. 409 when the role requires it. |
| `GET` | `/api/auth/two-factor/policy` | owner | — | `{ "roles" }` that must use two-step sign-in |
| `PUT` | `/api/auth/two-factor/policy` | owner | `{ "roles" }` | `{ "roles" }`. 409 when it would lock you out. |
| `GET` | `/api/auth/users` | owner | — | `{ "users": [{ "id", "name", "email", "role", "design", "messages", "createdAt", "twoFactor", "passkeys", "sso", "byGroup", "hasAddress", "ties", "reset" }] }`. `design` and `messages`: whether this person may change the design, and read what visitors sent. `reset` is an open reset link, `{ "by", "removesTwoFactor", "expiresAt" }`, or `null`. `by` is `null` for one made on the server. `byGroup`: the role came from a group at the identity provider. `hasAddress`: an email address is known, here or at a provider. `ties`: other members with an ID or address of this one, see `/api/auth/sso`. |
| `POST` | `/api/auth/users/{id}/reset` | owner | `{ "removeTwoFactor"? }` | `{ "token", "expiresAt" }`. The link is `/editor/?reset#<token>`. Not for yourself (409). |
| `DELETE` | `/api/auth/users/{id}/reset` | owner | — | `{ "ok": true }`. Ends the open reset link. 404 when there is none. |
| `PATCH` | `/api/auth/users/{id}` | `manageTeam` | `{ "role", "design"?, "messages"?, "roleId"?, "places"? }` | `{ "ok": true }`. `design` and `messages` count for editors. What is left out stays as it is. A role of the site is `"role": "custom"` with its `roleId`, and with `places` when it leaves them to the person. **403** when it is more than you have. |
| `DELETE` | `/api/auth/users/{id}` | owner | — | `{ "ok": true }` |
| `GET` | `/api/auth/invites` | owner | `offset` | `{ "invites", "more" }`. `forWhom` of an invitation is what whoever made it wrote to tell it apart, or `null`. |
| `POST` | `/api/auth/invites` | owner | `{ "role", "ttl_hours"?, "design"?, "messages"?, "forWhom"? }` | `{ "token", "role", "expiresAt" }`. Token shown once. `role` is `owner`, `editor`, `contributor`, `reviewer`, or `viewer`. `ttl_hours` 1–336, default 72. `design`: an editor may [change the design](@/run/roles.md#may-change-the-design), `messages`: they may [read form messages](@/run/roles.md#may-read-form-messages). Each is `false` when it is left out. `forWhom`: up to 64 characters that only the team reads. |
| `DELETE` | `/api/auth/invites/{id}` | owner | — | `{ "ok": true }` |
| `GET` | `/api/auth/roles` | `manageTeam` | — | `{ "roles", "builtIn", "permissions" }`. A role: `{ "id", "name", "holds", "reach", "places", "people", "mayGive" }`. `reach`: `everywhere`, `places` (those of the role) or `person` (chosen for each). A place: `{ "kind": "folder", "at" }`, `{ "kind": "page", "id" }`, `{ "kind": "collection", "id" }` or `{ "kind": "item", "collection", "id" }`. `mayGive`: you hold all of it yourself. |
| `POST` | `/api/auth/roles` | owner | `{ "name", "holds", "reach", "places"? }` | The role. At most 50 roles with 200 places each. |
| `PUT` | `/api/auth/roles/{id}` | owner | The same | The role. Counts at once for everybody who has it. |
| `DELETE` | `/api/auth/roles/{id}` | owner | — | **422** while somebody has it or a group gives it. |
| `POST` | `/api/auth/roles/places` | `manageTeam` | `{ "places" }` | `{ "names" }` of these places, in the same order. |

`endConnections` also ends the AI apps and keys of the account, which otherwise go on working. When two-step sign-in is turned on without it, they count as confirmed with the second step.

Invitees open `/editor/?invite=<token>` and create an email/password account. Passkey setup/invite routes remain for optional WebAuthn.

```sh
# Sign in as owner in the browser, then set SESSION to the
# __Host-gesso_session cookie value. GET /editor/ issues gesso_csrf.
curl -sS -c cj http://localhost:4848/editor/ >/dev/null
TOKEN=$(awk '$6 == "gesso_csrf" { print $7 }' cj)
curl -sS -b "gesso_csrf=$TOKEN; __Host-gesso_session=$SESSION" \
  -H "x-csrf-token: $TOKEN" \
  -H 'content-type: application/json' \
  -H 'origin: http://localhost:4848' \
  -d '{"role":"editor"}' \
  http://localhost:4848/api/auth/invites
```
Prefix: `/api/editor`. Session required. Writes need CSRF and a permission; `edit` except where noted.

### Dashboard and workspace

| Method | Path | Query | Response |
| --- | --- | --- | --- |
| `GET` | `/dashboard/summary` | — | `{ "draft", "live", "changed", "scheduled", "total", "items" }` counts pages, and `items` holds the same counts for the items of all collections. They overlap as the filters do: see [Standing](#standing). The trash is not counted. |
| `GET` | `/dashboard/pages` | `q`, `status` (`draft`\|`live`\|`changed`\|`scheduled`), `offset` | `{ "pages": [{ "id", "name", "slug", "updatedAt", "standing", "live" }], "more" }` 12/page. `standing`: see [Standing](#standing). `live` is the link visitors use, or `null` |
| `GET` | `/dashboard/activity` | `page`, `before` | `{ "events": [{ "id", "at", "action", "kind", "page", "title", "actor", "count", "open", "app", "suggestion" }], "more", "next" }`. Edits by one person to one page with less than 30 minutes between them are one event; `count` is how many. `open` is false when the page is gone or in the trash. `kind` is `page`, `item` or `part`, a [shared part](#shared-parts). What somebody did with a suggestion has the `action` `suggestion.keep`, `suggestion.discard` or `suggestion.undo`, the name of its `app` (`null` for the AI of the editor), and its id in `suggestion` as long as it can be opened. One that changes no page has `kind` `suggestion`. Pass `next` as `before` for older events. |
| `GET`/`PUT` | `/sites/{site}/policy` | — | `{ "requireApproval" }`. PUT is owner-only. |
| `GET` | `/dashboard/calendar` | `site`, `start`, `end` (ms, window 1–32 days) | `{ "schedules": [{ "kind", "id", "collectionId", "title", "standing", "at", "status" }], "ends": [the same], "releases": [{ "id", "name", "state", "at", "count" }], "approvals": [{ "kind", "id", "collectionId", "title", "standing", "dueOn"? }], "ready": [{ "kind", "id", "collectionId", "title", "standing" }], "online": [{ "kind", "id", "title", "at" }], "moreOnline", "wanted": [{ "id", "name", "dueOn" }] }`. `online`: what went online in the window without a plan, the first 500. `wanted`: releases that wait for a review until a day. `ready`: up to 50 approved drafts that are neither online nor planned. `kind` is `page`, `item` or `part` |
| `POST` | `/sites/{site}/calendar` | `{ "what": "start" \| "end" \| "release", "id", "from", "to" }` | Moves something planned. `from` is the moment you saw (ms), `to` the new one (`…Z` UTC). `{ "at", "with": [{ "id", "title" }] }`: `with` moved along. Needs `publish`. **409** `moved` when it is planned for another moment by now. |
| `GET` | `/sites/{site}/analytics` | `days` = 7 \| 30 \| 90 | `{ "rows": [[day, creates, keeps, publishes], …] }` |
| `GET` | `/sites` | — | `{ "sites": [{ "id", "name", "domain", "created_at", "publicUrl", "effectiveUrl", "openUrl", "lang", "search" }] }`. `publicUrl` is the owner's setting or `null`. `effectiveUrl` is what pages use, or `null`. `openUrl` opens the site: that address once visitors have come by it, the editor is used at it, or a host has the site, and `/` until then. |
| `PATCH` | `/sites/{id}` | `{ "name"?, "publicUrl"?, "lang"?, "timeZone"?, "search"? }` | site (owner only). `publicUrl: ""` removes the address. `search: true` publishes [`/search.json`](@/build/content-types.md#feeds-and-a-search-file). `timeZone` is a name such as `Europe/Lisbon`; it is `null` until somebody chooses one, which counts as `UTC`. Another zone writes the pages again once. Dates that an import read as a day without a time stay that day. Of imports made before Gesso kept that apart, **409** `dates_unclear` names how many dates at midnight UTC would become another day, with the `title` and `at` of one: send `midnightDates` (`days`\|`moments`) along to say what they are. 422 names the `field`. |
| `GET` | `/templates` | — | `{ "templates": [{ "id", "name", "description" }] }` (`blank`, `blog`, `changelog`, `club`, `event`, `handbook`, `journal`, `north-studio`, `portfolio`, `product-launch`, `restaurant`) |
| `GET` | `/templates/{id}` | — | full template JSON |
| `GET` | `/templates/{id}/preview` | — | HTML of the starter's home page. Query `name`: the site name to show. Only the editor can frame it. |
| `GET` | `/sites/{id}/appearance` | — | appearance document. `offline: true` while no page of the site is online; it is not stored |
| `PUT` | `/sites/{id}/appearance` | full document | saved document (`revision` must match or 409). Needs `manageAppearance`. `removed`: head tags left out, each `{ "tag", "reason" }`. `own`, as in `/design`, stores names and styles together with the rest; without it they stay as they are. `design` is only read. |
| `GET` | `/sites/{id}/appearance/overrides` | — | `{ "pages": [{ "id", "title", "slug", "font", "colors" }], "home"? }`: pages with a font or colors of their own that hide the theme. `home` is a theme with the look of the home page. |
| `POST` | `/sites/{id}/appearance/overrides` | `{ "pages": [id] }` (max 500) | Takes the font and colors off these drafts, after keeping a copy of each. As `GET`, plus `changed`. Needs `manageAppearance`. 400 when the site has no theme. |
| `GET` | `/sites/{id}/design` | — | Names for the look of the site: `{ "revision", "colors", "type", "space", "radius", "shadow", "width", "font", "weight", "line", "gradient", "text", "buttons", "classes", "own", "warnings" }`. A name is `{ "id", "name", "value", "dark"?, "css", "builtIn", "changed" }`; `dark` is the value of a color in dark mode. A text, button or block style (`classes`) has `style` instead of `value`. |
| `PUT` | `/sites/{id}/design` | `{ "revision", "own" }` | As `GET`. `own` holds only what the site adds or changes, by group. A built-in name without a `value` is only called differently. `own.dark` turns on dark mode: `device`, or `choice` when visitors may choose too. Needs `manageAppearance`. 409 `in_use` when a name that something uses is left out. `warnings` names what is hard to read: `{ "group", "id", "name", "state", "behind", "text", "background", "ratio", "needed" }`. `state` is `hover`, `focus` or empty. |
| `GET` | `/sites/{id}/design/uses` | one of `name` (`--site-c-sun`), `look`, `class` | Without a query, how often each is used: `{ "names", "looks", "classes" }`, by custom property or id. With one, where: `{ "places": [{ "id", "title", "live", … }] }`. |
| `POST` | `/sites/{id}/design/preview` | `{ "page"?, "look" }` | What an appearance document would come to, without storing it: `{ "design", "canvas"? }`. `design` is as in `GET /design`, `canvas` is what stands around that page. A new web font is left out. Needs `manageAppearance`. |
| `GET` | `/sites/{id}/parts` | `blocks`: ids, separated by commas. `used=true` | `{ "parts": [{ "id", "name", "revision", "updatedAt", "publishedAt", "standing", "hasUnpublishedEdits", "blocks"?, "used"? }] }`: [shared parts](#shared-parts). `used` counts where each one is shown: `{ "pages", "templates", "header", "footer" }`. |
| `POST` | `/sites/{id}/parts` | `{ "name", "node"? }` | **201** and the part as an editor page. Its blocks get new ids. Needs `design`. |
| `GET` | `/sites/{id}/parts/{part}/uses` | — | `{ "places": [{ "kind", "id", "title", "name", "draft", "live", "trashed" }] }` |
| `GET` | `/sections` | — | Ready-made sections by id: `{ "group", "name", "about", "search", "texts", "samples"?, "tree" }` |
| `GET` | `/sites/{site_id}/sections` | — | `{ "texts", "missing" }`: what this site puts into a section by itself, such as its form, by section and name of the text, and the sections it has nothing for yet |
| `GET` | `/sites/{site_id}/sections/{id}/preview` | — | HTML of a section in the look of the site. Only the editor can frame it. |
| `POST` | `/sites/{id}/appearance/webfont` | — | fetches the saved web font again; the saved document. Needs `manageAppearance`. |
| `GET` | `/sites/{id}/appearance/versions` | — | `{ "versions": [{ "id", "kind", "name", "author"?, "created_at" }] }`, newest first: the last 20 looks that were online. A change of the menu, the head tags or the analytics services alone is no new look |
| `GET` | `/sites/{id}/appearance/versions/{version}` | — | that appearance document |
| `POST` | `/sites/{id}/appearance/versions/{version}/restore` | `{ "revision" }` | Puts that look online. The saved document. The menu, head tags and analytics services stay as they are, and so do names for colors and styles that a page uses today and that look did not have. 409 when `revision` is not the current one. A shared part that was deleted since is left out. Needs `manageAppearance`. |
| `GET` | `/sites/{id}/menu` | — | `{ "revision", "links": [{ "label", "href", "depth" }] }` |
| `PUT` | `/sites/{id}/menu` | the same, up to 40 links | the saved menu. Needs `publish`, so also people who may not change the rest of the appearance can use it. `revision` is that of the appearance and must match, or 409. |
| `GET` | `/sites/{id}/analytics/providers` | — | `{ "tags": [{ "provider", "id" }], "providers": [{ "id", "label" }] }` |
| `PUT` | `/sites/{id}/analytics/providers` | `{ "tags": [{ "provider", "id" }] }` (max 8) | As `GET`, plus `staticExport`. Needs `manageSettings`, and a bypass reason while the site requires approval. 422 names the row as `tags.N` |

`theme` is `{ "font", "ink", "paper", "accent"?, "spacing" }`. `font` is one of `system`, `grotesque`, `humanist`, `geometric`, `serif`, `georgia`, `oldstyle`, `transitional`, `mono` or `code`; colors are `#rrggbb`. Blocks can use the colors as `var(--site-ink)`, `--site-paper`, `--site-surface`, `--site-line`, `--site-muted`, `--site-accent`, `--site-on-accent` and `--site-link`, and `--site-gutter` for the space at the sides of a page. `look: 1` draws the site header and footer: `header` is `{ "show", "center", "line", "button"?: { "label", "href" } }` and `footer` is `{ "show", "text", "menu" }`. With `look: 2`, which new sites have, a button without a destination has the type of the site as well. Without `look` a site keeps the plain list of links of earlier versions. Leave out `look`, `header` or `footer` to keep what is stored.

`header.logo` (`/media/<hash>.<ext>`) is a picture in place of the site name, which stays its description. Without it nothing changes on the pages.

Appearance may include `favicon` (`/media/<hash>.<ext>`, always the original; pages link to a [smaller copy](@/build/design.md#colors-fonts-and-styles-with-a-name) where one helps), `webfont_url`, `webfont_family`, and owner-only `head_html` (sanitized meta/link/allowlisted analytics). `webfont_url` must be a stylesheet from `fonts.googleapis.com`, `fonts.bunny.net`, `api.fontshare.com` or `use.typekit.net`, otherwise 422. The server sets `webfont`: `{ "css", "files", "bytes" }` when the site serves the font itself, or `{ "reason" }` when pages link to the service. `analytics` holds the tags from `/analytics/providers`; leave it out to keep them. `provider` is `plausible`, `fathom`, `umami`, `goatcounter`, `simple_analytics`, `google` or `cloudflare`. Legacy `plugins` (`reading-time`, `home-link`) are accepted on write, migrated into the [extensions](#extensions) catalog once, and not stored. Prefer that catalog for all ten first-party tools.

### Pages

| Method | Path | Notes |
| --- | --- | --- |
| `GET` | `/pages` | `{ "pages": [{ "id", "name", "slug", "updatedAt" }], "next"? }`. Query `site_id`, `after`, `limit` (default/max 200). |
| `POST` | `/pages` | `{ "title", "slug"?, "site_id"?, "starter"?, "layout"?, "timeZone"?, "lang"? }`. Without `slug` the address is made from the title. Empty slug = home. First page creates site `Site` / `localhost`. `starter` (`blank`\|`local-business`\|`local-business-hair`\|`local-business-food`\|`local-business-repairs`\|`local-business-other`\|`north-studio`\|`product-launch`\|`blog`\|`journal`\|`portfolio`\|`changelog`\|`restaurant`\|`club`\|`event`\|`handbook`) is only for a new site (no `site_id`, empty slug), and so are `timeZone` and `lang`, the language that the pages say they are in, such as `pt-BR` (`en` without it). The words of the starter come in it too, where Gesso has them: English, Portuguese (Brazil) and Spanish. `layout` (`blank`\|`article`\|`landing`\|`about`\|`contact`\|`prices`\|`gallery`\|`team`) is for later pages, and so is `template`, the id of a [saved template](#templates). Send only one of the three. **201** editor page JSON. |
| `GET` | `/pages/{id}` | `{ "id", "kind", "name", "slug", "siteId", "root", "publishedAt", "hasUnpublishedEdits", "revision" }`. `revision` goes up by one with every draft write. `kind` is `page` or `item_template`; a template has `collectionId` and its `slug` is `null`. |
| `PATCH` | `/pages/{id}` | `{ "title"?, "slug"? }`. Leaves the page content alone. An address in use answers [409](#addresses) and says by what. |
| `GET` | `/pages/{id}/presence` | Query `client` (this tab), `leaving`, `place` (where this person writes: the id of a block, or for an item the key of a field, with `/` and the number of the paragraph for a long text; empty for nowhere). Any role. `{ "revision", "editedBy", "editedAt", "people", "user" }`. `people` is everyone else with the page open in the last 75 seconds, as `{ "name", "you", "place"? }`. |
| `GET` | `/pages/{id}/canvas` | What the published page shows besides its own tree: `{ "siteId", "root", "webfont", "before", "after", "lists", "extras"? }`. `before` and `after` are `[{ "region": "header" \| "nav" \| "footer", "node" }]`. `lists` maps a collection slug to `{ "name", "items" }`, published items only. Query `fields` names what the lists read, for example `posts.title,posts.cover` (default: what the stored draft reads, max 200). |
| `POST` | `/sites/{site}/pages/drafts` | What to look at before several pages go online together: `{ "ids", "known"? }`, up to 100 ids → `{ "chosen", "drafts", "languages" }`. `chosen` has each page as `drafts` of `checks` has a draft, with its own `findings` and `seen`, and also `plan` and `settled` (visitors see all of it already). `drafts` are the other drafts that visitors would miss, without those in `known`. `languages` is as in `checks`. |
| `POST` | `/sites/{site}/pages/bulk` | `{ "action", "ids", "seen"?, "plans"?, "with"?, "languages"? }`, up to 100 ids. `action`: `publish`, `unpublish` or `trash`, each with the right that it needs for one page. Every page stands alone, with its own review and checks: `{ "done", "failed", "results": [{ "id", "ok", "error"? }], "with", "more" }`. `more` as for many items. `seen` gives the token of each page, `{ "id": "…" }`, and `plans` for `unpublish` and `trash` the date it was planned for. `with` and `languages` go with `publish`, as for one page. |
| `GET` | `/sites/{site}/pages` | summaries `{ "pages", "next_after" }`, query `after`, `limit`. With `q`: the pages with these words in their title or address, the best first, at most `limit`, and `"more": true` when there are others. With `at`: the page at this address (`at=` for the home page), with a second one if that has the same title. |
| `DELETE` | `/pages/{id}` | Move to the trash. Needs `delete`. **204** |
| `POST` | `/pages/{id}/restore` | Take out of the trash. Needs `delete`. |
| `DELETE` | `/pages/{id}/permanent` | Delete a trashed page for good, with its versions, comments and reviews. Owner-only. **204** |
| `POST` | `/pages/{id}/publish` | Needs `publish`. Optional body `{ "seen", "with", "menu", "languages", "example" }`. `seen` is the token of the `checks` you read: exactly that goes online, or nothing, see [What you were shown](#what-you-were-shown). `{ "revision" }` alone checks no more than the revision, else [409](#versions-and-changes). `{ "id", "slug", "title", "publishedAt", "version", "standing", "canPutBack", "hostGetsItAt", "staticExport", "error", "missingImages", "path", "url", "open" }`. `version` is the published version this made or left online. `canPutBack`: this publish changed what visitors see, and there is something to put back. `hostGetsItAt` (Unix ms) is when a connected host gets it, or `null`; webhooks wait for the same 30 seconds. `missingImages` counts the images and linked files that visitors do not get, because they were deleted from the media library. `staticExport`: `ok` (visitors see it), `building` (still being written, poll `/publish/status`), `failed` (`error` says why), `no_site`. `url` is `null` without a public address. `open` is `url` once that address leads here, and `path` until then. `with` lists up to 100 drafts of the site to publish in the same step, each as `{ "id", "seen" }`: items, designs, shared parts or pages. An id alone is enough for a draft that holds nobody else's changes and no plan. `checks` offers them. Either all go live or none: a refusal has `"error": "with"` and the `id` of the draft. `menu: true` also adds the page at the end of the menu, or, for an item, the page that lists it. `languages: true` turns on the links to the other languages in the header. `example` is for a site made from a starter: `[{ "text", "what" }]`, all of the example that you know is still on these pages. If a page or the header and footer have more of it, the answer is **409** `example` with the `id` and `title` of the page, and nothing goes online. |
| `POST` | `/pages/{id}/put-back` | Needs `publish`, but no approval. What was public before the last publish goes online again, and the draft stays as it is. Optional body `{ "version" }`: only while this published version is live. `{ "id", "title", "version", "standing", "noticesLeft", "plan", "staticExport", "error", "path", "url", "open" }`. `plan` is `null`, or the plan that this publish had ended, `{ "publishAt", "again" }`: `again` is `false` when its day has passed. `noticesLeft`: a webhook or a host already has the version that left. **409** `published_since`, `not_public`, `no_earlier`, or `address_taken` with `inTheWay` when something else has the old address by now. |
| `POST` | `/pages/{id}/back-to-live` | `{ "base"?, "client"?, "batch"?, "accept"?, "user"? }`, as for a [change](#versions-and-changes). The draft becomes what visitors see. `{ "changeId", "draft" }`: undo the change to have the edits again. |
| `POST` | `/pages/{id}/unpublish` | Needs `publish`. For a page that is planned, `?plan=` names the `publish_at` you saw, else **409** `look_first`. So does `DELETE` of a page or an item. `{ "id", "publishedAt": null, "staticExport", "error" }` |
| `GET`/`POST` | `/pages/{id}/bound` | What the nodes connected to a collection show: `{ "item", "nodes", "problems", "drafts"?, "drawn"? }`. `drawn` maps the id of an icon, video, form, logo or menu to its HTML. `drafts` names collections with nothing on the site yet, whose drafts are shown instead. A template is filled with an item: `?item=` chooses it, drafts included. POST `{ "tree", "item"?, "page"?, "values"? }` does the same for a tree that is not saved. `values` (`long`, `short` or `empty`) fills the fields of the item with other values, to test a design. `problems` maps a node id to the reason its connection does not work. Texts in lists are cut to 10,000 bytes, and lists end after 4 MB: this is for a design, not for reading content. |
| `GET` | `/pages/{id}/preview` | HTML of the draft as it would be published, for the browser. Also `/items/{id}/preview`. While nobody has read a draft that an app wrote, it loads nothing from other sites unless the query has `outside=true`. Query `page` for a later page of a list, and `item` for the item that fills a template. Scripts and embeds do not run in it. 409 when there is nothing to show: a collection without an address, or a template without items. |
| `GET` | `/pages/{id}/checks` | What to look at before publishing, also `/items/{id}/checks`: `{ "path", "url", "live", "findings": [{ "code", "level", "title", "message", "fields"?, "nodes"?, "links"?, "drafts"?, "samples"?, "known"? }], "drafts", "standing", "waiting", "review", "menu", "languages", "atOnce", "shownOn"?, "seen", "plan" }`, worst first. `seen` names this answer for `publish`. `plan` is `null` or `{ "publishAt", "by", "you", "current" }`: `current` is `false` while the draft says something else than what was planned. `level` is `stop` (publishing will be refused), `warn` or `note`. `known`: visitors see this problem already. `live` is the path visitors use now. `waiting` lists changes by others that go out too, `{ "name", "agent", "edits", "at" }`, and `review` says whether an approval is missing. `menu`: whether the menu leads to the page, `null` when it cannot be added. For the first item of a collection it is about the page that lists the items, and `list` is that page, `{ "id", "title", "online" }`. `languages` is `false` for the first translation that goes online while nothing in the header leads to the other languages, and `null` otherwise. `atOnce`: nothing here needs a look first. `shownOn` is there for a shared part: `{ "pages", "everywhere" }`, how many live pages show it, and whether it stands around every page. `lays` is there for a layout: the name of the content type it is for. `link_missing` and `link_draft` are links of the draft itself. `template_links` and `site_links` name dead links of the item template and of the menu, header or footer, which the draft cannot mend. A link without a slash in front starts at the page it is on. `drafts` lists what visitors would not find: `{ "id", "title", "kind", "path"?, "collection"?, "suggested", "ready", "sample", "in_menu", "scheduled_for"?, "public", "waiting", "review", "seen", "findings" }`. `kind` is `item`, `template`, `page` or `part`, `collection` the name of an item's collection. Without a `suggested` one something would be missing. For a shared part they are the pages whose draft shows it while the live page does not, none of them `suggested`. One that is not `ready` still has something that a starter made up, or publishing would refuse it. `findings` are those of that draft by itself, and one with `drafts` is settled when one of these ids goes out too. `sample` came with the starter and nobody changed it. `in_menu` is one that the menu, header or footer leads to. Send those to publish as `with`, with their `seen`. The finding `part_draft` names shared parts that are not published yet. The finding `sample_fact` names texts and pictures of a starter or a ready-made section that nobody has changed. Its `samples` are `{ "text", "what", "at"? }`: `what` is one of `phone`, `hours`, `address`, `price`, `claim`, `text` or `picture` (with its description as `text`), and `at` the block or field, absent for what search engines read. `sample_hours` names opening hours of the example beside other ones on the same page. Mail and web addresses are in `sample_address`, and `sample_frame` is the footer of the starter. `text_empty` is a text that waits in one entry of a list while another entry has it, such as the amount of a new price. The note `same_elsewhere` names other pages that still say what this draft no longer says, such as an old phone number, in `places`: `[{ "id", "title", "kind" }]`. The finding `list_drafts` is a list that visitors would find empty. |
| `GET` | `/pages/{id}/live` | `{ "path", "url", "open", "home", "pages", "front", "live" }`. Where visitors find the page now; `path` is `null` when it is not published. `open` is `url` once that address leads here, and `path` until then. `front` is the title of the page at `/`, or `null`, and `live` counts the published pages. For the home page, `pages` lists `{ "id", "title", "slug" }` of others that could replace it. |
| `POST` | `/pages/{id}/home` | Needs `publish`. Makes a published page the home page. The page that was there gets its earlier address back. `{ "id", "slug": "", "staticExport", "error" }`. 409 when it is not published. |
| `POST` | `/publish/rebuild` | Needs `publish`. Updates the live site again and returns the status of `GET /publish/status`: after a failure it has `error`, `failedSince` (ms) and `hint`, which says what visitors see meanwhile and whether Gesso tries again by itself |
| `GET` | `/content.zip` | Needs `manageSettings`. All content as Markdown and JSON with the files of the library, streamed; query `site`; one at a time for each person, else `429`. See [Take your content with you](@/run/take-along.md) |
| `GET` | `/export.zip` | writers; `gesso-site.zip` of the managed public directory, streamed; one at a time for each person, else `429` |
| `GET`/`POST`/`DELETE` | `/pages/{id}/schedule` | GET: `{ "publish_at", "status", "reason", "by", "you", "current", "with"? }` or `null`. `with` names the other drafts planned for that moment, as `[{ "id", "title" }]`. POST `{ "revision", "publish_at", "seen"?, "with"?, "menu"?, "languages"? }` (`…Z` UTC): `seen` and `with` as for publish. What was planned together before moves along. DELETE 204, with `?with=true` for all that were planned together. Changes need `publish`. `reason` says why a schedule is `stale` or `failed`. Statuses: `pending`, `published`, `stale`, `failed`. What goes online is the draft as it was when it was planned. Later edits, whoever makes them, wait in the draft until somebody plans it again. `current` is `false` while the draft says something else than the plan. It ends as `stale` when nobody had approved it by then. |
| `GET`/`POST` | `/pages/{id}/approval` | GET `{ "status", "revision", "note", "submitted_by", "reviewed_by", "required", "can_submit", "can_approve", "conflict", "can_request_changes", "can_withdraw", "can_bypass", "history": [{ "action", "by", "note", "at", "current" }] }`. `conflict` is why you cannot approve: `submitted` (your own submission) or `edited` (you changed the draft since the last approval). `reviewers` are up to five names of others who can approve a draft that changed after somebody had looked at it, otherwise empty. `outside` is there for whoever can decide: the links, embeds and pictures of other sites that the draft brings and the live version does not have, `[{ "what", "url" }]`. POST `{ "action", "revision", "note" }` with `action` `submit` \| `approve` \| `request_changes` \| `withdraw`. Statuses: `unenrolled`, `draft`, `in_review`, `changes_requested`, `approved`. `submit` needs `edit`; `approve` and `request_changes` need `approve`; `withdraw` is owner-only. `asked` names the people who were chosen, `due_on` the day it is needed by, and `can_ask` whom you can choose: `submit` takes `reviewers` (ids) and `due_on` (`2027-05-07`). |
| `GET`/`POST`/`DELETE` | `/pages/{id}/end` | The day it goes offline by itself, also `/items/{id}/end`. GET: `{ "endAt", "status", "reason", "by", "you" }` or `null`. POST `{ "endAt", "known" }`: `known` is the day you saw, or `null`; another one answers **409**. DELETE with `?known=`: **204**. Needs `publish`. |
| `GET`/`POST` | `/pages/{id}/suggestions` | Another text by whoever may comment, also `/items/{id}/suggestions`. GET `?part=` names a block or a field: `{ "text" }`, `null` where none can be suggested. POST `{ "nodeId", "text", "body" }` begins a comment thread with a [suggestion](#suggestions-of-ai-apps). |
| `GET`/`PUT` | `/pages/{id}/seo` | GET `{ "revision", "title", "url", "metadata" }`. PUT `{ "revision", "metadata" }`. Metadata: `title`, `description`, `canonical`, `noindex`, `social_title`, `social_description`, `social_image`, `redirects` (≤25 [old addresses](#addresses)). Stale revision → 409. |
| `GET` | `/pages/{id}/link-targets` | `{ "current", "published", "drafts", "redirects", "unsupported": [{ "host", "sources" }], "missingImages" }`. `unsupported` lists the old addresses a connected host cannot redirect. |
| `GET` | `/sites/{site}/addresses` | `?at=` with up to 64 paths and commas between them, such as `about,blog/first`. `{ "live", "drafts" }`: those that visitors can open, also by a redirect, and those where only a draft is. A path in neither has nothing. Somebody who works on a part of the site gets only the drafts in it. |
| `GET` | `/pages/{id}/comparison` | `{ "revision", "draft", "live", "approved", "looked" }`. The draft beside what visitors see, each as `{ "title", "slug", "metadata", "root" }`. `live` is `null` while the page is not published. `approved` is what was approved last, with `by`, `you` and `at`, or `null`. `looked` is what a reviewer saw who asked for changes, also with their `note`, until it is approved or online. For an item they are at `/items/{id}/approved` and `/items/{id}/looked`: `{ "slug", "data", "seo", "by", "you", "note", "at" }`. Any role. |
| `GET` | `/sites/{site}/seo` | `{ "pages": [{ "id", "slug", "title" }], "next_after" }`. With `review=true`: `{ "count", "pages", "mend", "mend_count", "page" }`, where every page also has `double` (another page has the same title). `mend` are the first 200 pages with something to mend in their title or address, and `mend_count` says how many there are. `pages` has all pages of a site with up to 200, and is empty on a larger one. `page` is the one whose id is in the query `page`, or `null`. With `review=true` and `q`: `{ "pages", "more" }`, up to 50 with these words in their title or address, the best first, and whether there are others. |

### Templates

All of these need the `design` permission, except the list of saved templates.

| Method | Path | Notes |
| --- | --- | --- |
| `GET`/`POST` | `/sites/{site}/page-templates` | GET `{ "templates": [{ "id", "name", "created_at" }] }`, any role. POST `{ "page", "name" }` keeps a copy of the draft of a page. **201**. **422** on `name` when it is taken, and for the 101st template. |
| `DELETE` | `/sites/{site}/page-templates/{id}` | **204**. Pages made from it stay. |
| `GET` | `/sites/{site}/template-file` | The [template file](@/build/template-files.md) as a zip. Query `name`, `about`, `author`, `licence`, `pages` (ids with commas between them, default: all), `look` and `entries` (`true` or `false`). |
| `GET` | `/sites/{site}/template-file/contents` | What that file would hold, with the same query: `{ "template", "pages", "parts", "collections", "forms", "pictures", "entries", "look", "size", "notes" }`. `notes` says what is left out. |
| `POST` | `/sites/{site}/template-file` | Look at a file, multipart with the field `file`, at most 12 MB. Adds nothing. The same summary, with `file`, the name to use it by, and `leads_to`, the hosts of its links. **422** with a sentence when it is not accepted. |
| `GET` | `/sites/{site}/template-file/{file}/pages/{at}` | HTML of one of its pages, counted from 0, for a frame. `?look=true` draws it with its own colors and fonts. No scripts, and nothing from another host. |
| `POST` | `/sites/{site}/template-file/{file}` | `{ "look" }`. Adds what is in it as drafts, all of it or nothing. **201** `{ "pages", "parts", "collections", "forms", "pictures" }`. Needs `edit` too, and the rights to change content types or colors and fonts when the file brings them. **409** when the file is no longer there: it waits for a day, one for each person. |

### Addresses

Pages, items, redirects and the names Gesso keeps for itself share one set of addresses. A write that would take one in use answers **409** and says what is in the way:

```json
{
  "error": "conflict",
  "field": "slug",
  "message": "/docs/setup/ is already the address of the page \"Setup\".",
  "inTheWay": { "kind": "page", "id": "01J…", "title": "Setup", "path": "/docs/setup/", "trashed": false }
}
```

`kind` is `page`, `item`, `redirect` or `reserved`. Changing the address of something published leaves a redirect behind.

`redirects` also takes addresses from an earlier site: capitals, dots, underscores, other alphabets, up to 512 bytes, and one query that has to match exactly (`/?p=12`). A full link is cut to its path. An exact path with query wins over the path alone, and that over the same path in other capitals. A redirect never hides a page or a file.

### Collections and items

Changing collections and fields needs `manageSchema`. JSON uses snake_case.

| Method | Path | Body / query |
| --- | --- | --- |
| `GET` | `/kits` | Templates for collections: `{ "kits": [{ "id", "name", "singular_name", "description", "route", "title_field", "fields" }] }`. `?language=pt-BR` or `es` gives their names and texts in that language. |
| `GET`/`POST` | `/sites/{site}/collections` | POST `{ "name", "slug"?, "singular_name"?, "description"?, "route"?, "kit"?, "related"?, "pages"?, "language"? }` → **201** with a required `title` text field, or with the fields of the `kit`. `related: true` also makes the collections those fields point into. `pages: true` also makes a design for the items and a draft page at the route that lists them. Without `route` the kit decides, if its address is free; `null` is no pages. `language` is the one of the names that come from the kit, as in `GET /kits`. |
| `PUT` | `/sites/{site}/collections/order` | `{ "ids" }`. **204** |
| `GET`/`PATCH` | `/collections/{id}` | `{ "id", "site_id", "name", "slug", "singular_name", "description", "route", "template_page_id", "title_field", "settings", "items", "live", "fields" }`. PATCH any of `name`, `singular_name`, `description`, `route`, `template_page_id`, `title_field`, `settings`. Whatever is left out stays as it is, also single `settings` and the fields in `settings.seo`; `null` empties one of those. `slug` stays, because pages and the public API use it. |
| `GET`/`PUT` | `/collections/{id}/own` | Which entry stands for your account as an author. GET: `{ "name", "fields": { "author": { "collection", "item"? } } }` for each field that names who wrote something. PUT `{ "item" }`, or `null`, on the collection of the authors. Needs `edit`. |
| `DELETE` | `/collections/{id}` | **204**. **409** `in_use` with `message`, `pages`, `fields` and `places` while a page, the header, the footer, a component, or a field or template of another collection uses it. |
| `POST` | `/collections/{id}/duplicate` | `{ "name"? }` → **201**. Copies fields and settings, not items. |
| `POST` | `/collections/{id}/fields` | `{ "name", "key"?, "type"?, "required"?, "position"?, "help"?, "options"? }` → **201** |
| `PUT` | `/collections/{id}/fields/order` | `{ "ids" }` → the collection |
| `PATCH`/`DELETE` | `/fields/{id}` | PATCH any of those keys. A new `key` moves the values and every connection along. A new `type` converts the values: when some would be lost it answers **409** `would_lose` with `conversion`, and does it with `"accept_loss": true`. DELETE takes the values away first, in pieces when there are thousands. When it is refused in between, for example because you were signed out or the site asks for approval now, it answers **409** `half_done`: `items` have lost their value for good, and the field is still there. The same is true when the server stops in between. Send it again to finish. The audit log has `field.deleting` with the number of items until the field is gone, and then `field.delete` in its place. |
| `GET` | `/sites/{id}/templates` | `{ "templates": [{ "id", "collection_id", "title", "updated_at", "published_at", "assigned", "standing" }] }`: the item templates of all collections. |
| `GET`/`POST` | `/collections/{id}/templates` | Pages that lay out one item. POST `{ "title"?, "copy_of"?, "language"? }` → **201**, an editor page that starts with the fields of the collection, already connected. The first one is assigned to the collection. |
| `GET` | `/collections/{id}/rows` | The table: `{ "rows", "total", "next", "counts", "refs" }`. Query `q`, `state` (`draft`\|`scheduled`\|`live`\|`changed`\|`trashed`, which [overlap](#standing)), `sort` (a field, `$title`, `$updated_at`, `$published_at`, `$created_at`, `$slug`, `$position`, `$author`; `-` in front for descending), `filter` (a JSON list of up to 5, as in a [connection](#connecting-a-node-to-a-collection)), `fields`, `after`, `limit`. |
| `GET` | `/collections/{id}/items.csv` | The same list with every field, as a file. Query `q`, `state`, `sort`, `filter`. |
| `GET` | `/collections/{id}/place` | `?item=` and the query of the list → `{ "number", "total", "previous", "next" }`. `number` is 0 when the item is not in it. |
| `GET` | `/collections/{id}/address` | `?text=` (a title or an address) and `item` → `{ "wanted", "problem", "slug", "path" }`. `slug` is free. |
| `GET`/`POST` | `/collections/{id}/views` | Saved lists: `{ "views": [{ "id", "name", "shared", "mine", "query" }] }`. POST `{ "name", "shared"?, "query" }` with `q`, `state`, `sort`, `filter` and `columns`. `shared` needs `manageSchema`. |
| `PATCH`/`DELETE` | `/views/{id}` | Your own views, or shared ones with `manageSchema`. |
| `GET`/`POST` | `/collections/{id}/items` | GET whole items, query `status`, `after`, `limit` (default 50, max 200). A page of very long items ends sooner: go on with `next_after`. POST `{ "slug"?, "status"?, "data", "seo"? }`, default status `draft`. Without `slug` the address is made from the title. An `id` (a ULID) of your own makes it safe to send twice: the second answer is **200** with `"repeated": true`. |
| `POST` | `/collections/{id}/items/drafts` | `{ "ids", "known"? }` → `{ "drafts", "chosen" }`: `drafts` is what these items need to be found and complete, as in `checks`, without the drafts whose ids are in `known`. `chosen` says of the items themselves who else wrote in them, what they are planned for, and their `seen`. Send the chosen ones as `with` of a bulk `publish`. |
| `PUT` | `/collections/{id}/items/order` | `{ "ids", "after"? }`. The order by hand. **204** |
| `POST` | `/collections/{id}/items/bulk` | `{ "action", "ids", "set"?, "unset"?, "add"?, "remove"?, "detach"?, "with"?, "seen"?, "plans"? }`, up to 200 ids. `set` gives a field a value and `unset` empties it. `add` and `remove` change a field that holds several values, `{ "tags": ["…"] }`, and leave its other values alone. `with` goes with `publish`: up to 100 other drafts, whose results come back under `with`. `seen` gives the token of each item, `{ "id": "…" }`, and `plans` for `unpublish` and `trash` the date it was planned for. `action`: `set`, `publish`, `unpublish`, `trash`, `restore`, `delete`. `{ "done", "failed", "results": [{ "id", "ok", "error"? }], "with", "more" }`. After ten seconds the answer comes with what is done until then, and `more` is `true`: send those that have no result yet again. |
| `GET` | `/sites/{site}/find` | Items of every collection by title, `?q=`, `limit`. Each has `path`, the address on the site, or `null`. Without `q` the last edited ones. With `in` it [searches every text](#search-in-all-texts) instead. |
| `GET` | `/sites/{site}/items` | To choose a reference: `{ "items": [{ "id", "collectionId", "title", "slug", "state" }], "next" }`. Query `collection`, `q`, `after`, `limit`, or `ids`. |
| `GET`/`PATCH` | `/items/{id}` | See below. |
| `DELETE` | `/items/{id}` | To the trash, and off the site. Needs `delete`. **204**. **409** `referenced` with `referrers` when other items point at it; `?detach=true` empties those fields. |
| `POST` | `/items/{id}/publish`, `put-back`, `back-to-live`, `unpublish`, `restore`, `duplicate` | As for a page. |
| `DELETE` | `/items/{id}/permanent` | From the trash for good. Owner-only. **204** |
| `GET` | `/items/{id}/references` | `{ "referrers" }` |
| | `/items/{id}/live`, `presence`, `schedule`, `approval`, `comments` | As for a page. |

Max 100 collections per site, 64 fields per collection. `seo.published_at` is the publication date visitors see (`…Z` UTC). Without it, that is the moment the item first went live. An item that was never public and has a date in the future is not published by `publish`: it is planned for that moment, and `standing` in the answer says so. Changing it needs `publish`.

An item body can be up to 1 MiB, and one text or rich text value up to 512 KiB.

`settings`: `sort` (the default order), `feed`, `feed_full`, `public_api` (`false` keeps the collection out of REST and GraphQL), `seo` (`title`, `description`, `image`: the field used when an item sets none).

#### Search in all texts

`GET /sites/{site}/find?in=all&q=555+0100` finds words and numbers in the drafts: what a visitor reads, without the formatting.

- `in`: `all`, or any of `pages`, `layouts`, `sections` (shared parts), `items`, `media` (names and descriptions) and `menu` (with the header and the footer), separated by commas.
- `status`: `live`, `changed`, `scheduled` or `draft`. Files and the menu have none and are left out then.
- `limit`: 20, at most 50. `after`: the `next` of the answer before.

Capital letters and accents make no difference, and a part of a word is enough. With several words, all of them have to be in the same page or item. A query of at least five digits compares only digits, so `5550100` finds `(555) 0100` and a link to `tel:+15550100`. When it has more than nine digits, places with the same last seven are listed as well, at the end. From 2 letters, up to 200 bytes; otherwise **422**.

```json
{
  "hits": [{
    "kind": "item", "id": "01J…", "title": "Contact", "collectionId": "01J…", "at": "body",
    "before": "Call (", "found": "555) 0100", "after": " before noon.", "inTitle": false,
    "path": "/blog/contact/", "standing": { "public": true, "pending": "none", "goesLiveAt": null, "review": null }
  }],
  "searched": { "read": 14000, "all": 25000 },
  "next": "…"
}
```

`kind` is `page`, `layout`, `section`, `item`, `media` or `menu`. `at` is the block of a page or the field of an item: `/editor/?page={id}&block={at}` and `/editor/?item={id}&field={at}` open there. Titles come first, then headings, then the rest, and of two that are as good the last edited. One answer reads a limited amount of text. While `searched.read` is smaller than `searched.all`, the rest was not looked at yet; go on with `next`, which is `null` at the end. Forms, comments and old versions are not searched.

#### Editing an item

An item has a draft (`slug`, `data`, `seo`) and, once published, `live` with what visitors see. `state` is `draft`, `published`, `changed` (live, with edits that wait) or `trashed`. `first_published_at` is when it was first public, also while it is off the site. `problems` lists what has to be fixed before it can be published; a draft may be incomplete.

`PATCH /items/{id}` changes single fields: `{ "set"?, "unset"?, "slug"?, "seo"?, "base"?, "client"?, "batch"?, "accept"?, "yields"?, "was"? }`. The last six work as for a [page](#versions-and-changes), so two people can edit different fields, and different paragraphs of one text, at the same time. `was` has the key of each long text. A clash answers **409** with `overlaps` and the `item` as it is now. The answer is the item after the save. To get it without the long texts that you have already, add `?have=` with `texts` from your last answer about this item. Then `same` names the fields that are left out of `data`: a field you sent says what you sent, any other what it said before. `$live` stands for `live.data`. Without `have` nothing is left out. A save never puts anything online: use `publish`, which checks every field and answers **422** with all `problems` at once:

```json
{
  "error": "validation",
  "field": "published_on",
  "message": "This field is required.",
  "problems": [{ "field": "published_on", "code": "required", "message": "This field is required." }]
}
```

`code` is `required`, `type`, `format`, `pattern`, `choice`, `too_small`, `too_large`, `too_short`, `too_long`, `too_few`, `too_many`, `duplicate`, `missing_reference`, `missing_media` or `unknown`. The field of a repeater row is named like `sources[0].link`.

The older form `{ "slug"?, "status"?, "data"? }`, which replaces all of `data`, still works. `"status": "published"` publishes. When `data` or `slug` leaves out or replaces something that somebody else wrote and nobody has published, the answer is **409** `look_first` with their names in `by`; send `seen` from `GET /items/{id}/checks` to go on.

#### Field types

| Type | Value | Options |
| --- | --- | --- |
| `text`, `longtext` | text | `min`, `max` (characters), `pattern` |
| `richtext` | [the HTML of formatted text](#rich-text) | `min`, `max` (characters of the text) |
| `number` | number | `min`, `max` |
| `date` | `2026-12-31` | |
| `datetime` | `2026-12-31T09:30:00Z` | |
| `bool` | `true` or `false` | |
| `select` | a value, or a list with `multiple` | `options`: `[{ "value", "label" }]`, `multiple`, and then `min`, `max` |
| `image`, `file` | id of a file in the library | |
| `gallery` | list of ids | `min`, `max` |
| `url`, `email`, `color` | text; a color is `#1a2b3c` | `url`, `email`: `pattern` |
| `ref`, `multiref` | id of an item, or a list | `collection`: the slug it points into. `multiref`: `min`, `max` |
| `repeater` | list of rows | `fields`: `[{ "key", "name", "type", … }]`, `min`, `max` |
| `json` | any JSON | |

`default` fills a new item; `"$now"` in a date is the day it is made. `unique` refuses a value that another published item has (texts, numbers, dates and `ref`). `placeholder` is shown in an empty field. An option that does not apply to the type is refused.

#### Rich text

A `richtext` value is HTML. The server cleans it when it is written and answers with what it stored, so read the value back from the response. A `PATCH` leaves the fields it does not change as they are.

| Allowed | Attributes |
| --- | --- |
| `p` `h2`–`h6` `blockquote` `hr` `br` | none |
| `strong` `em` `u` `s` `code` `mark` `sub` `sup` (`b` and `i` are kept) | `code`: `class="language-…"` |
| `a` | `href`, `rel`, `target="_blank"` |
| `ul` `ol` `li` | `ol`: `start`. `li`: `data-checked="true"` or `"false"` for a task |
| `pre` with `code` | `class="language-…"` |
| `figure` `figcaption` | `data-size`: `small`, `medium` or `full`. `data-embed`: the address of a video, map or calendar that the Embed block accepts |
| `img` | `src` (`/media/…` only), `alt`, `width`, `height` |
| `video` | In a `figure`. `src` (`/media/….mp4` or `.webm`), `aria-label`: its name, `width`, `height` |
| `audio` | In a `figure`. `src` (`/media/….mp3`, `.m4a`, `.ogg` or `.wav`), `aria-label` |
| `ul` as a gallery | `data-gallery`: pictures in a row, `2` to `5`. Every `li` holds one `figure` with an `img` |
| `aside` | A callout. `data-tone`: `note`, `tip` or `warning` |
| `details` `summary` | Text that folds out. `summary` comes first and holds one line |
| `p` as a button | `data-button`: `filled` or `outline`. Holds one `a` and nothing else |
| `table` `thead` `tbody` `tr` `th` `td` | `th`, `td`: `colspan`, `rowspan` |

`h1` becomes `h2`. Other elements are removed and their text is kept, except where the text is not content (`script`, `style`, `svg` and the like). Pictures, videos and audio from other addresses are removed: upload them to `/media` first.

A `figure` with only a link to a `/media/…` file, and a caption if you like, is shown as a file with its name and format: `<figure><a href="/media/….pdf">Price list</a></figure>`. Published players also have controls and the captions of the video; leave both out when you write.

```html
<ul data-gallery="3"><li><figure><img src="/media/….jpg" alt="Oak boards"></figure></li></ul>
<aside data-tone="tip"><p>Bring a bag.</p></aside>
<details><summary>How long does it keep?</summary><p>Three days.</p></details>
<p data-button="filled"><a href="/order/">Order bread</a></p>
```

A gallery without pictures, a button without an address and text that folds out without its line lose that form. Their words stay. In Markdown a callout is `> [!NOTE]`, `> [!TIP]` or `> [!WARNING]`; the others are written as these elements.

### Media

| Method | Path | Notes |
| --- | --- | --- |
| `GET` | `/media` | Query `q` (≤300 chars), `kind` (`image`, `video`, `audio`, `document`), `mime`, `limit` (default 50, max 199), `before` (`{createdAt}.{id}`), `unused`. `{ "items", "next", "limits" }`; `limits` has the largest size of each kind in bytes. Items: `id`, `kind`, `mime`, `bytes`, `name`, `alt`, `width` and `height` (0 without a picture), `durationMs` (or `null`), `src`, `variants`, `captions`, `createdAt`. |
| `GET` | `/media/{id}` | One item. |
| `POST` | `/media` | `multipart/form-data`: `file` required, `alt` optional. **201** or **200** if the hash already exists. The kind comes from the content: **415** for a file the library does not take, **422** for a damaged one, **413** above the limit of its kind. An upload can take up to an hour and is cut off after 30 seconds of silence. |
| `PATCH` | `/media/{id}` | `{ "alt"?, "name"?, "captions"? }`. Returns the item. `captions` is the whole list for a video: `[{ "mediaId", "language", "label", "default" }]`, each a WebVTT file of the library and one per language. With `requireApproval` on it needs an approval while the live site shows that image. |
| `DELETE` | `/media/{id}` | Needs `delete`. **204**. **409** `in_use` with `message`, `pages`, `items` and `places` while something uses the file; `?force=1` deletes it anyway and updates the live site: pages that name an image are published without it until the same file is uploaded again. |
| `GET` | `/media/{id}/usage` | `{ "pages": [{ "id", "title", "draft", "published" }], "places": [{ "kind", "id", "title", "name", "draft", "published", "trashed", "collection_id" }], "versions", "more" }`. `kind` is `part` (a shared part), `item`, `field`, `header`, `footer`, `component` (a saved one from before shared parts), `favicon`, `appearance`, `form`, `plugin`, `site`, `review` or `captions` (of a video, whose id is in `id`). `versions` counts the pages and items with a saved version that uses the file. |
| `POST` | `/media/{id}/replace` | `{ "replacementId" }`, a file of the same kind → `{ "pagesUpdated", "itemsUpdated", "referencesUpdated", "pageIds", "itemIds" }` |
| `GET` | `/media/{name}` | **Public** file. Cacheable, ETag, byte ranges. Everything but photos is sent with a sandboxing CSP. PDF, audio and video open in the browser; other documents are downloads under their name in the library. SVG is compressed once published. |

### Standing

Wherever a page or an item is listed or opened, `standing` says what visitors see and what waits:

```json
{ "public": true, "pending": "planned", "goesLiveAt": "2027-05-07T08:00:00Z", "review": "approved" }
```

- `public`: visitors see it, in whatever version.
- `pending`: `none`, `changes` when draft and live version differ in content, or `planned`, with `goesLiveAt`.
- `olderPlan`: there, and `true`, while the draft says something else than what goes live then.
- `review`: `in_review`, `changes_requested`, `approved` or `null`.
- `endsAt`: there while a day is chosen on which it goes offline.
- `releaseId`: there while it waits in a [release](#releases).
- `unreadBy`: the name of the agent that made the draft, while no person has kept or published it.

The filters follow from it: `live` is everything public, `changed` what is public and differs, planned or not, `scheduled` everything planned, and `draft` what is neither public nor planned.

### What you were shown

Publishing puts online what you have seen, and nothing else. `checks` names what it says in `seen`, for the draft itself and for each one that can go along. Send it back with `publish` or `schedule`:

- When a draft has moved since, nothing goes online: **409** `moved` with its `id`, `title`, `what` (`text`, `published`, `plan` or `review`), `by` and a `message`. Read `checks` again.
- Without `seen`, a draft goes online only when there is nothing to tell. When it holds changes by somebody else, or an agent, when it is planned for a date, or when it belongs to a release, the answer is **409** `look_first` with `id`, `title`, `by`, `plan` and a `message`.

The names stay with a text for as long as it is not public, also when undo, a restored version or a copy brings it back.

### Versions and changes

Prefix: `/sites/{site}/pages/{page}/`, or `/sites/{site}/items/{item}/` for an item. An item has the same history: a version or change carries `item_id` instead of `page_id`, and a restore answers with the item.

| Method | Path | Notes |
| --- | --- | --- |
| `GET`/`POST` | `changes` | GET `{ "changes", "next_after" }`. POST `{ "source"?: "user"\|"ai", "patch", "keep"?, "base"?, "client"?, "batch"?, "accept"?, "yields"?, "was"?, "user"? }` → **201** |
| `POST` | `changes/{id}/keep` | `{ "base"?, "client"?, "batch"?, "accept"?, "user"? }`. Also does a restore of a page again that was undone. |
| `POST` | `changes/{id}/undo` | same. 409 when a later change was kept. A restore of a page, and `back-to-live`, can be undone after later changes too, with title and search settings: what was written since stays, and it is 409 only when that is in the same place. |
| `GET`/`POST` | `versions` | POST `{ "name" }` → **201**. GET `{ "versions": [{ "id", "page_id", "site_id", "name", "kind", "created_by", "author", "created_at", "put_back" }], "nextAfter" }`, newest first, with `?limit=` (50, at most 200) and `?after=` for the older ones. `put_back`: it was online before, and somebody put it back. `kind` is `named` (room for 50), `published` (the latest 20, then one a day for 90 days, then one a month), `hourly` (how an hour of editing left it: 7 days, then one a day for 90 days, 8 MB at most) or `safety` (kept before a big change, the latest 10). `author` is a display name, `null` when the account is gone. |
| `GET`/`DELETE` | `versions/{id}` | GET returns an editor page (preview). DELETE **200**, needs `delete`. |
| `POST` | `versions/{id}/restore` | `{ "only"?, "base"?, "client"?, "batch"?, "accept"?, "user"? }` → editor page with `changeId`: undo that change to have the edits again. `null` when the draft said the same already. `only` lists ids of blocks, or keys of fields of an item (`$slug`, `$seo.title`): each is put back by itself, and the rest stays, title and settings too. |

A write to a draft can say what it was based on:

- `base`: the page `revision` the editor loaded. Without it, nothing is compared.
- `client`: any id for the editor tab (`A-Z a-z 0-9 _ -`, up to 64). Its own writes since `base` do not count as someone else's.
- `batch`: an id for this write, same format. Sending the same batch again returns the first result and changes nothing.
- `accept`: a revision the user has seen and chose to overwrite. Only the paragraphs or values that both changed are taken from this write.
- `yields`: a revision the user has seen and chose to keep. What both changed stays as it is, and the rest of this write is saved.
- `was`: what stood in a formatted text before this edit, by the id of its block: `{ "start", "end", "text" }`. The first `start` and the last `end` characters of the new text (in UTF-16 units) stood there already, with `text` between them. With it, different paragraphs are put together. The server uses it only when that text was really stored or sent before.
- `user`: the id of the account that made the edit. If another account is signed in by the time it arrives, nothing is written: **409** `other_account`.

Saved writes return the change plus `revision`, `behind` (the draft also holds edits this editor has not loaded) and `repeated`. If others changed other fields, blocks or paragraphs since `base`, both edits are kept. If they changed the same ones, nothing is written:

```json
{
  "error": "conflict",
  "message": "Ana changed this page.",
  "by": { "name": "Ana", "you": false },
  "revision": 42,
  "overlaps": [{ "node": "01J…", "field": "text", "gone": false }],
  "page": { "id": "01J…", "revision": 42, "root": {} }
}
```

`field` is `text`, another property name, `style.<property>` or `block` (moved or deleted). `gone` means the block was deleted. For a text whose paragraphs could be compared, `meetings` has only those that both changed: `[{ "node", "field", "places": [{ "ours", "theirs" }] }]`. `overlaps` is empty when the history needed to compare is no longer kept. To overwrite, resend with `accept` set to `revision`; to leave the other version, with `yields`. The version that was not chosen becomes a `safety` version.

A `patch` is a list of ops, applied together or not at all:

| Op | Fields |
| --- | --- |
| `insert` | `parent`, `index`, `node` |
| `remove` | `id` |
| `move` | `id`, `parent`, `index` |
| `set` / `unset` | `id`, `prop`, `value` (`set` only): text, level, address and so on |
| `set_style` / `unset_style` | `id`, `prop`, `value` (`set_style` only): a CSS property. `tablet:` in front applies it at 768 px and narrower, `mobile:` at 480 px and narrower, for example `mobile:font-size` |
| `insert_section` | `parent`, `index`, `section`, `texts`?, `ids`?: a ready-made section with your words in it. `texts` maps the names from `/sections` to words. The answer holds the `insert` it became |
| `set_content` | `id`, `content` |
| `set_binding` | `id`, `binding`: `{ "collection", "field"?, "props"?, "list"? }`, or `null` to disconnect |

A node in `insert` may carry its `binding`. A refused patch answers **422** with `"field": "patch"` or `"binding"` and the reason in `message`.

A patch of a page that [changes the design](@/run/roles.md#may-change-the-design), sent or kept by somebody without the permission `design`, answers **403** and writes nothing:

```json
{
  "error": "needs_design",
  "message": "Only people who may change the design can change how this looks: Heading “Opening hours”.",
  "block": { "id": "01J…", "kind": "heading", "name": "Heading “Opening hours”" }
}
```

What counts is the page before and after, not which ops lead there. A suggestion (without `keep`) is always stored. Whoever keeps it needs the permission.

#### Shared parts

A shared part is edited, saved, reviewed and published through the routes for pages, with the id of the part. Its `kind` is `part`. A page shows it with a block:

```json
{
  "id": "01J…",
  "kind": "part",
  "props": { "part": "01H…", "own": { "01K…": { "text": "Come by", "href": "/visit" } } },
  "children": []
}
```

`own` is what this page says itself, by the id a block has in the part: `text`, `href`, `src` and `alt`. The published page holds the blocks of the part and no trace of it. Publishing a page does not publish its parts: `checks` names those that are not published yet, and their ids can go into `with`. A version that shows a part which is in the trash or offline cannot be put back online: 422 on `part` names it.

`around` in the appearance document lists the parts at the top and at the bottom of every page: `{ "header": [id], "footer": [id] }`.

#### Names in styles

A style value can use a name of the site design, such as `var(--site-c-sun)`, `var(--site-text-lead)`, `var(--site-space-l)` or `var(--site-radius-m)`. A name the site does not have is refused: 422 on `style` names it. So is a `look` that is no text or button style of the site: 422 on `look`. Both hold for a new shared part too. What is on the page already can be moved and copied, also when its name is gone since.

A property can say when it applies, with prefixes in this order: a screen (`tablet:`, `mobile:`), `dark:` for dark mode, and one state, as in `mobile:dark:hover:color`. A state wins over dark mode, and dark mode over a screen.

| State | While | On |
|---|---|---|
| `hover` | it is pointed at | every block |
| `parent-hover` | the block around it is pointed at | every block |
| `focus`, `active` | it has the keyboard focus, or is pressed | links and buttons |
| `visited`, `current` | its page was visited, or is this one | links and buttons |
| `open` | it is folded out | texts that fold out |
| `enter` | where a block comes from when it scrolls into view | every block |

In a state and in dark mode only colors, shadows and the like can change. `visited` takes colors only, `enter` takes `opacity`, `transform` and `filter`. `checked` and `disabled` are kept for later. A value holds the functions a style may use, such as `calc()`, `clamp()`, `linear-gradient()` and `color-mix()`, and never `url()`.

The property `look` gives a heading, text or link a text style and a button a button style: `{ "op": "set", "id": "01J…", "prop": "look", "value": "title" }`. `classes` gives any block up to eight block styles, by id with a space between them: `"card wide"`. Which of them wins is their order in the design, not in the text. 422 on `classes` names one the site does not have.

#### Connecting a node to a collection

A `collection-list` node repeats its children for the items of a collection. A node inside it, or on the template of the collection, shows parts of the current item:

```json
{ "collection": "posts", "field": "author.title", "props": { "href": "$url" } }
```

A field is the key of a field, `key.other` for a field of the item a reference points at (one step), or one of `$url`, `$slug`, `$title`, `$published_at`, `$updated_at`, `$author`, `$index`. `props.shown` names a field without which the block is left out. The others fill `href`, `src`, `alt`, `label` or `datetime` separately. The node property `format` writes a date as `date:long`, `date:medium` or `date:iso`, and a number as `number:0` or `number:2`, in the language of the site. A node whose value is empty is left out of the page.

`list` says which items:

| Key | Meaning |
| --- | --- |
| `sort` | Up to 3 of `{ "field", "dir": "asc" \| "desc" }`. Without it the order set for the collection, else the newest first. |
| `filter` | Up to 5 of `{ "field", "op", "value" }`; an item has to match all. `op`: `eq`, `ne`, `contains`, `gt`, `gte`, `lt`, `lte`, `empty`, `not_empty`. The value `"$current"` stands for the item a template shows. |
| `limit`, `offset` | 1 to 1000 items, and how many to leave out first. |
| `per_page` | 1 to 200 items on each page. One list of a page can have it. |
| `near` | `true`: on the page of an item, the items next to it in this order: those behind it, and where there are too few, those in front of it. The item itself is left out. For a layout of the same collection, without `offset` and `per_page`. |
| `empty` | Text shown when nothing matches. |
| `hide_empty` | `true`: without such a text, the section around a list with nothing in it is left out of the page. |

The visual diff in the editor uses GET preview plus the live draft; there is no separate diff endpoint.

### Preview links

A link shows drafts to somebody without an account. The address is in the answer that makes it and nowhere else: Gesso keeps a hash.

| Method | Path | Body / notes |
| --- | --- | --- |
| `GET`/`POST` | `/pages/{id}/preview-links`, `/items/{id}/preview-links` | Needs `edit`. A link to this one draft. GET `{ "links": [Link], "hasPage", "maySite" }`, those of the whole site included. POST `{ "days", "password"?, "comments"?, "note"? }` → **201** Link with `url`. `days`: 1 to 90. `password`: 8 to 200 characters. `note`: who it is for, up to 80. **409** when the draft has no address, such as the design of items. |
| `GET`/`POST` | `/sites/{site}/preview-links` | A link to the whole draft site. GET needs `edit` and lists every link; one to a draft has `about: { "type", "id", "title" }` and `hidden`, true while the draft has no address, for example in the trash. POST needs `publish`; the body is the same. |
| `DELETE` | `/preview-links/{id}` | Withdraw it. Your own, or any with `publish`. `?comments=true` also deletes the conversations that guests began with it, and needs `publish`. **204** |

Link: `id`, `whole`, `password` and `comments` (booleans), `note`, `talks` (how many conversations guests began with it), `by`, `createdAt`, `expiresAt` (milliseconds), `works`, `mayWithdraw`, `mayDeleteTalks`. `works` turns false when the link runs out, or when its maker loses the permission to make it. A site has up to 200 links that work; ended ones go after 30 days.

What guests open is under `/_preview/{secret}/`. It is HTML for people, not an API, and can change.

### Comments, inbox, notifications

| Method | Path | Body / notes |
| --- | --- | --- |
| `GET`/`POST` | `/pages/{page}/comments`, `/items/{item}/comments` | On an item, `nodeId` is the key of a field. GET `{ "threads": [Thread] }`. POST `{ "body", "nodeId"? }` (1–2000 chars) **200** Thread. |
| `POST` | `/pages/{page}/comments/{thread}/replies` | `{ "body" }` |
| `POST` | `/pages/{page}/comments/{thread}` | `{ "action": "resolve" \| "reopen" }` |
| `DELETE` | `/pages/{page}/comments/{thread}` | Needs `publish`. Deletes a thread that a guest began, with every answer. **409** for one of the team. **204** |
| `GET` | `/sites/{site}/inbox` | Needs `comment`. `{ "comments", "reviews", "requests" }`. A review has `by` and `at`: who sent it or asked for changes, and when. |
| `GET` | `/sites/{site}/desk` | Any signed-in user. `{ "waiting", "more", "seen", "comments", "messages", "url", "onlyHere" }`: the list on Home and in the bell. `waiting` holds reviews and requests to decide, suggestions of AI apps, drafts of AI apps that nobody has read, and unread notifications, with `kind`, `id`, `title`, `by`, `note`, `at`, `guest` and `count`. `more` is what it leaves out, `seen` goes back when something is marked as read, `comments` counts open conversations. `onlyHere` is there and `true` while the site answers at an address that only this computer can open. |
| `GET` | `/people` | Needs `comment`. `{ "people": [{ "id", "name" }] }`, for mentions. `@Name` in a comment notifies that person. |
| `GET` | `/notifications` | Any signed-in user. `{ "unreadCount", "notifications": [{ "id", "kind", "siteId", "pageId", "itemId", "pageTitle", "threadId", "reviewId", "detail", "actorName", "guest", "count", "createdAt", "readAt" }], "seen": { "at", "guests" } }`. Up to 100 about the team and 20 with `guest`, unread ones first; `unreadCount` counts all. One with `guest` stands for all comments of guests on a draft: `count` says how many are new, and the rest is about the last one. Its `actorName` is what somebody with a preview link entered. |
| `POST` | `/notifications/{id}/read?at=&guests=` | `at` and `guests` are the `seen` of the list that somebody read. What came later stays unread. Without them, it is read up to now. **204** (viewers allowed) |
| `POST` | `/notifications/read-all?at=&guests=` | The same for all of them. **204** |
| `GET`/`PUT` | `/notifications/preferences` | Any signed-in user. PUT `{ "mentions", "comments", "reviews", "schedules", "forms" }` (booleans). Response `{ "preferences", "email", "mailEnabled", "canReceiveForms" }` |
| `GET`/`PUT` | `/sites/{site}/mail` | **Owner.** PUT any of `{ "enabled", "from", "smtpHost", "smtpPort", "smtpUsername", "smtpPassword", "resendApiKey", "clearSmtpPassword", "clearResendApiKey" }`. GET never returns secrets: `{ "enabled", "from", "resendConfigured", "smtpHost", "smtpPort", "smtpUsername", "smtpConfigured", "waiting", "failures" }` |
| `POST` | `/sites/{site}/mail/test` | **Owner.** Sends one mail to you. `{ "sent", "to", "error"? }` |

Thread JSON uses camelCase: `id`, `pageId` or `itemId`, `nodeId`, `status` (`open`\|`resolved`), `createdAt`, `resolvedAt`, `messages`. `quote` is the text that a guest pointed at. `changeId` and `changeState` name the text that was suggested with it, and what became of that. `shared` is true while guests of a preview link can read the thread. A message has `id`, `authorName`, `guest`, `body` and `createdAt`; with `guest`, nobody checked the name.

### Releases

Drafts and changes with one review, one plan, one publish and one way back. An entry is `{ "id", "kind", "targetId", "title", "seen", "gone", "settled", "needsApproval", "waiting", … }`. Calls that decide or publish take `seen`: `[{ "id", "seen" }]` for the entries you were shown. **409** `moved` when one of them is different by now, and **422** `release` with `problems`: `[{ "id", "title", "message" }]` when something is in the way. Then nothing goes online.

| Method | Path | Notes |
| --- | --- | --- |
| `GET`/`POST` | `/sites/{site}/releases` | GET `{ "releases": [{ "id", "name", "state", "review", "publishAt", "entries" }], "canEdit" }`. `state` is `open`, `planned`, `published` or `put_back`. POST `{ "name", "from"? }`: `from` is a release that was put back, whose entries come along. **201** |
| `GET`/`PATCH`/`DELETE` | `/releases/{id}` | A release with its entries and what you may do. PATCH `{ "name"?, "note"? }`. DELETE leaves the drafts as they are. |
| `GET` | `/releases/{id}/drafts` | Query `q`. Drafts that can go into it: `{ "drafts": [{ "kind", "id", "title", "page_kind"?, "collection"?, "language"? }], "more" }`. `language` is there on a site with several. |
| `POST` | `/releases/{id}/entries` | `{ "drafts": [id] }`, `{ "ticked": [id] }` to leave out what cannot go in and read why in `left`, or `{ "change" }` with `kind` `appearance.update` and `document`, `redirect.create` with `from` and `to`, or `unpublish` with `id`. **409** `in_release` when it is in another one, and **409** while this one is planned. |
| `DELETE` | `/releases/{id}/entries/{entry}` | The release without it. |
| `POST` | `/releases/{id}/review` | `{ "action": "submit" \| "approve" \| "request_changes", "note", "seen", "reviewers"?, "due_on"? }` |
| `POST` | `/releases/{id}/check` | `{ "problems" }`, without publishing anything. Needs `publish`. |
| `POST` | `/releases/{id}/publish` | `{ "seen" }`. All of it, or none. Needs `publish`. |
| `POST`/`DELETE` | `/releases/{id}/schedule` | `{ "publishAt", "seen" }`. DELETE takes the plan back. Needs `publish`. |
| `POST` | `/releases/{id}/put-back` | What was there before goes online again, all of it or none. Needs `publish`. |

### What others do

`GET /stream` is a stream of server-sent events for one tab. Query `client` (this tab) and `page` or `item`, the draft it has open. Event `draft` has what `presence` says, with `id`, `standing`, `round`, which is another text when the review or the plan moved on, and `talk`, which is another one when the comments are. Event `desk` says that the list of what waits may be another one. **503** when 100 connections, or 4 of yours, are open: ask `presence` now and then instead. The connection ends with the session. The demo has none.

### Approval policy

With `requireApproval` on, these answer **409** `approval_required` without an approval or an owner's bypass. Without the setting, whoever has `edit` and not `publish` gets the same answer for the order of items, the description of a picture that visitors see, and your own details in the header or footer: they can ask for it.

- publishing, scheduling and unpublishing a page or an item, its end date, making a page the home page, and moving a published page or item to the trash
- the order of items that visitors see, and the menu, footer and forms in another language
- the changes, offers, answers and the trial of `/sites/{site}/locations`, and your own details in `/sites/{site}/start` once the site is public and they stand in the header or footer
- taking an import back of which visitors see something
- creating or changing a published item in the older form that writes it as a whole
- changing something of a collection or its fields that visitors see, while the collection has published items, and deleting either of them. `singular_name`, `help`, `required` and the rules in `options` are free, and so is `description` without a feed. The `name` and the order of fields count while the items have pages with the built-in layout
- `PUT` of the appearance, the analytics services and `/sites/{site}/metrics`
- creating a form, changing its `active` state, changing its Turnstile, `maxSubmissions` or `allowedOrigins` settings while it is open, and deleting an open form
- `PATCH /sites/{site}`
- installing, enabling, disabling and uninstalling an extension, and the settings of an enabled one
- forcing the deletion of media that is shown live

A call that changes nothing needs no approval.

An owner skips the approval with this header. The value is a percent-encoded reason of 3 to 200 characters. It is written to the audit log. **422** if it is malformed, **403** for everyone else.

```
X-Gesso-Approval-Bypass: Wrong%20phone%20number%20on%20the%20home%20page
```

Pages are approved through `/pages/{id}/approval`. Changes without a draft are proposed as a request:

| Method | Path | Notes |
| --- | --- | --- |
| `GET` | `/sites/{site}/reviews` | Needs `comment`. Query `status` = `pending` \| `decided`, `before`. `{ "requests", "nextBefore" }` |
| `GET` | `/sites/{site}/reviews/reviewers` | Needs `edit`. Query `kind`, and `drafts`: ids that go online with it, separated by commas. `{ "reviewers": [{ "id", "name" }] }`, who can approve such a change of yours. |
| `POST` | `/sites/{site}/reviews` | Needs `edit`. `{ "kind", "targetId"?, "change"?, "message"?, "reviewers"?, "due_on"?, "corrects"? }` → **201**. `reviewers` (ids) and `due_on` (`2027-05-07`) as for a draft. `corrects` is an earlier request of yours that this one takes the place of. **422** when the change changes nothing. `change` is the body the direct route takes, with the same limits. For `item.update`, `data` names only the fields that change: the others stay as they are in the draft, and `null` empties one. An `appearance.update` that changes only `links` needs `publish` from one of the two people, and any other one `manageAppearance`. `changes` in the answer shows the values as they will be saved, with rich text already cleaned, and as `planned` the date of a plan that ends with it. |
| `GET` | `/reviews/{id}` | Needs `comment`. The request with `digest`, `changes` (path, before, after), `waiting` (changes by others in the draft that go online with it, as in `checks`), `replaces` (`{ "path", "text", "by" }`: what others wrote in the draft and nobody published, in a field that the request fills with something else), `outdated`, `canApprove`, `conflict` (`submitted`, `edited`, or `permission` and `design` when neither of the two may make the change), `nobodyElse` (nobody besides you could approve it, and you cannot), `canDecline`, `canWithdraw`. `asked` and `dueOn` say who was asked, and by when. `look` has what the sender was shown besides, such as `frames`: pages as they will be, `[{ "name", "src" }]`. For whoever sent it there are `change`, and `cameBack` while they still have to say what becomes of it. |
| `GET` | `/reviews/{id}/look/{target}` | Needs `comment`. HTML of a page that is online, as it will be with this change. Only the editor can frame it. |
| `POST` | `/reviews/{id}` | `{ "action": "approve" \| "decline" \| "withdraw" \| "leave", "digest", "note"? }`. Approving applies the change. `digest` must match what you read, or 409. When the change would come to something else than what the request shows, it answers 409, and the request is `stale`. `decline` without a `note` makes one that is `outdated` `stale`. `leave` is for whoever sent it, when it came back. |

`kind`: `item.create` (`targetId` is the collection), `item.update`, `item.delete`, `appearance.update`, `page.unpublish`, `page.home`, `page.trash`, `collection.delete`, `field.delete`, `form.create` (no `targetId`, and `change` without `settings`), `form.open`, `form.close`, `media.delete`. These take the body of their own route in `change`: `item.end`, `page.end`, `item.order` (`targetId` is the collection), `appearance.restore` (`{ "version" }`), `media.describe`, `collection.update`, `field.update`, `field.order`, `site.details`, `site.details.undo`, `import.undo` (`{}`), `location.change`, `location.change.back`, `location.trial`, `location.trial.end`, `location.offers`, `location.where` and `location.answer`. `menu.words` and `form.words` take `{ "lang", "words" }`, and `pages.publish` takes `{ "ids", "menu"?, "languages"?, "example"? }`. `conflict` is `submitted` for your own request, and `permission` or `design` when neither the requester nor you may make the change directly.

### Audit log

Owner-only.

| Method | Path | Notes |
| --- | --- | --- |
| `GET` | `/audit` | Query `category`, `actor`, `text`, `from` and `until` (Unix ms), `before`, `steps` (`false` leaves out `change_record` and `change_undo`, the suggested changes and undone edits of page drafts). `{ "entries": [{ "id", "at", "since", "edits", "event", "actorId", "actorName", "subject", "label", "ip", "detail" }], "nextBefore", "categories" }`, 50 per page |
| `GET` | `/audit.csv` | Same filters. CSV of up to 50,000 rows. |
| `GET`/`PUT` | `/audit/keep` | `{ "days" }`, 30 to 3650, or `null` for forever. |

A `change_keep` entry without `detail` stands for all draft saves of one sitting: `edits` counts them, `at` is the last one and `since` the first (`null` for a single save). It gets a new `id` when it grows. For every other event `edits` is 1.

### AI

| Method | Path | Notes |
| --- | --- | --- |
| `GET`/`PUT`/`DELETE` | `/ai/key` | PUT `{ "provider", "key" }`. Providers: `openai`, `anthropic`, `google`, `mistral`, `groq`, `xai`. GET `{ "configured", "provider"?, "hint"?, "team"? }`. `team`: the shared key counts for you, `{ "provider", "model", "asked", "each" }`. |
| `GET`/`PUT`/`DELETE` | `/ai/team` | Owner. The [key of the team](@/write/ai-help.md#one-key-for-the-team). PUT `{ "provider", "key"?, "model", "base_url"?, "on", "roles", "each", "all" }`; without `key` the stored one stays. Answers `{ "team", "roles", "used" }`, never with the key. `POST /ai/team/test` tries one. |
| `GET`/`POST` | `/sites/{site}/pages/{page}/ai/prompts` | POST `{ "prompt", "selection"? }` → **201** `{ "prompt", "change" }` with `source: "ai"`, `status: "proposed"`. 75 s timeout. |
| `POST` | `/sites/{site}/ai/ask` | What the editor asks. `do` is `edit`, `text`, `picture`, `summary`, `page` or `entry`. The answer is one line of JSON for each thing that happens: `text` while the model writes, `again` when it is asked a second time, and at the end `done` or `error`, with the tokens that were `used`. An `error` has `code` and `message`. `unfit` also has `detail`: what was wrong with the answer, in English. |

Keep or undo via the change-log routes above.

### Suggestions of AI apps

What the review of a suggestion uses. `{change}` is its id, such as `ch_4k2p`. Reading and replying need `comment`, everything else `edit`.

| Method | Path | What it does |
| --- | --- | --- |
| `GET` | `/sites/{site}/changes/{change}` | `{ "id", "note", "app", "state", "createdAt", "expiresAt", "seen", "docs", "outside", "replies", "can" }`. `state` is `open`, `kept`, `partly_kept`, `discarded`, `published` or `expired`. A doc is a page, an item, a file or a value of the site, with `clashes`: the places that somebody changed since. `outside` names each new address that leads away, `[{ "what", "url", "of" }]`. `others` of a doc names changes that are not of the suggestion and wait in the same draft. `still` says that it was taken back in the draft and visitors go on reading it. `seen` names this answer for `keep` and `discard`. A page of which one part was decided and another waits is listed once for each `status`. `places` of a doc maps a block, or a block, a dot and a field, to the name that leaves it out. `undo` says that it can be taken back by itself, `trashed` that the page is in the trash, and `lacks` what is missing to keep it: `design`, `publish`, `delete`, `approval`, or `room` when the page would be too large. |
| `GET` | `/sites/{site}/changes/{change}/of/{subject}` | One page or item `{ "before", "after", "fields", "refs", "media", "looks", "revision" }`. `looks` names the looks of shared parts by their ids. `before` is `null` for a draft that the app made. With `?status=kept` or `?status=undone` it is what was decided. |
| `GET` | `/sites/{site}/changes/{change}/of/{subject}/checks` | What publishing this page would find after it is kept, in the form of the [checks of a page](#pages). Nothing is kept. |
| `POST` | `/sites/{site}/changes/{change}/keep` | `{ "seen", "only"?, "clashes"? }`. `only` lists ids of docs. `clashes` says for an id `"leave"`, or `{ "replace": revision }` to put the suggestion in the place of what somebody wrote. **409** `moved`, `decided` or `look_first`, and nothing is kept. **422** when it uses a name or a style that the design of the site has no more. |
| `POST` | `/sites/{site}/changes/{change}/discard` | `{ "seen", "only"?, "places"? }`. With one id in `only`, `places` lists names of `places` of that doc and drops only those. New drafts that nobody edited go to the trash. **409** as for `keep`. |
| `POST` | `/sites/{site}/changes/{change}/reopen` | `{ "only"? }`. Brings back what was discarded or taken back, with its drafts. **404** when nothing can come back: it came with a file, or the app withdrew it. |
| `POST` | `/sites/{site}/changes/{change}/undo` | `{ "only"? }`. Takes back what was kept. What was written elsewhere since stays. **409** when somebody changed the same place, with who it was. |
| `POST` | `/sites/{site}/changes/{change}/reply` | `{ "text" }`, for the app to read. |
| `POST` | `/sites/{site}/changes/{change}/picture` | `{ "url" }`: a picture that the suggestion names. The server gets it and answers with its bytes, up to 10 MB. **404** for every other address. |

### AI apps

What the screen **AI apps** uses. The interface for the apps themselves is `/mcp`; see [Work with Claude or ChatGPT](@/write/claude.md).

| Method | Path | Notes |
| --- | --- | --- |
| `GET` | `/connect` | `{ "address", "levels": [{ "level", "allowed", "tools" }], "connections": [{ "id", "kind", "name", "host", "source", "level", "may", "mine", "stopped", "person", "createdAt", "lastUsedAt", "endsAt" }], "next", "limits" }`. `host` is where the app signed in, `source` the host of its description. `stopped` is true while the role of the person needs two-step sign-in and this was connected without. `level` is `look`, `suggest` or `publish`. Your own come first and complete. People who may manage the team also get those of others, 100 at a time; `next` is `null` or where the list goes on. `limits` is `null` without the right to change settings. |
| `GET` | `/connect/others?after=` | The next part: `{ "connections", "next" }`. `after` is `next` from before. Needs the right to manage the team. |
| `POST` | `/connect/request` | `{ "query" }`, what an app put into its link. `{ "app", "from", "returnTo", "local", "site", "person", "levels", "same", "full" }`. `same` is `null` or `{ "count", "createdAt", "lastUsedAt" }` of your connections with this app. For a request that cannot be granted: `{ "app", "from", "returnTo", "local", "problem", "back" }`, where `back` takes the error to the app if the person wants that. |
| `POST` | `/connect/decision` | `{ "query", "level"?, "replace"? }` → `{ "redirect" }`. Without `level` the answer is no. `replace` ends the connections in `same` when the app picks up the new one. **422** when you have 50. |
| `POST` | `/connect/check` | Asks the public address once whether it answers. `{ "reach": "ok" \| "computer" \| "network" \| "notHttps" \| "dns" \| "tls" \| "silent" \| "other" }` |
| `POST` | `/connect/keys` | `{ "name", "level", "days": 30 \| 90 \| 365 \| null }` → **201** `{ "id", "key" }`. The key is shown once. |
| `PUT` | `/connect/limits` | `{ "perMinute", "perDay", "kilobytes" }`. Needs the right to change settings. |
| `DELETE` | `/connect/{id}` | **204**. Your own, or any with the right to manage the team. |

### Extensions

The [tools that come with Gesso](@/run/addons.md#the-tools-that-come-with-gesso). Any role may `GET`; only owners install, enable, disable, and configure.

| Method | Path | Notes |
| --- | --- | --- |
| `GET` | `/sites/{site}/extensions` | `{ "extensions": [{ "id", "name", "version", "category", "summary", "installed", "enabled", "config", … }], "integrations", "canConfigure" }` |
| `POST` | `/sites/{site}/extensions/{id}/install` | Install from the compiled catalog. **200** item. Unknown id → 404. |
| `POST` | `/sites/{site}/extensions/{id}/uninstall` | **204** |
| `POST` | `/sites/{site}/extensions/{id}/enable` | **200** item |
| `POST` | `/sites/{site}/extensions/{id}/disable` | **200** item |
| `PUT` | `/sites/{site}/extensions/{id}/config` | `{ "config" }` merged against the extension schema. **200** item |

Catalog ids: `reading-time`, `home-link`, `table-of-contents`, `external-links-noopener`, `rss-feed`, `llms-txt`, `json-ld-article`, `contact-form`, `publish-stats`. `locations` is there too, see [Many locations in one website](@/run/locations.md).

### Deploy

Owner-only. Credentials are [encrypted](@/run/security.md#secrets-at-rest). Remote URLs are SSRF-checked (no private, loopback, or metadata addresses).

| Method | Path | Notes |
| --- | --- | --- |
| `GET` | `/deploy` | `{ "targets", "kinds": ["cloudflare","workers","netlify","s3","webhook"] }`. A running target has `progress: { "done", "total" }`. `outdated` is true when the live site changed since the last deploy. |
| `GET`/`PUT`/`DELETE` | `/deploy/{kind}` | PUT body: adapter fields plus optional `token` / `accessKey` / `secretKey`, `autoDeploy`. Never returns secrets. |
| `POST` | `/deploy/{kind}/now` | **202**. Records `running`, then success/failed. |

Cloudflare: `accountId`, `project`. Workers: `accountId`, `script`, optional `bucket` with `accessKey` and `secretKey`. Netlify: `siteId`. S3/R2: `endpoint`, `bucket`, `region`, `prefix` (stale-key pruning runs only when `prefix` is non-empty). Webhook: `url`, optional bearer `token`; `url` is returned shortened, and sending that text back keeps the address.

### Running a server

Owner-only, except where it says otherwise. `proof` is `{ "currentPassword" }` or `{ "assertion" }` of a passkey.

| Method | Path | Notes |
| --- | --- | --- |
| `GET`/`PUT` | `/switch` | `{ "readOnly", "offline", "message" }`. `host` has what was switched on the server. While it is read-only, writes get 503 `read_only`, except those that take access away and the visits of support, and tools of `/mcp` that change something answer with an error that begins with `read_only`; while it is offline, the site answers 503. |
| `GET`/`PUT` | `/updates` | `{ "on" }`, for the [daily look](@/run/update.md#hear-of-a-new-version) for a newer Gesso. Reading needs `manageSettings`, and changing it an owner. Switching it on looks at once. `{ "on", "maySwitch", "feed", "version", "newest", "problem", "news": { "newer", "security", "readAt" } }`, where `problem` is `null`, `missing`, `unreachable` or `unreadable` |
| `POST` | `/backups/with-key` | The proof as body. A backup that has the key to its saved passwords in it. |
| `POST` | `/backups/restore/look` | `{ "backup" }`, one of the list. What is in it: `{ "id", "site", "createdAt", "people", "files", "bytes", "key", "owners", … }`. `key` is `missing` when its saved passwords need the key of another server. |
| `POST` | `/backups/restore/file` | The archive as body. The same answer. |
| `POST` | `/backups/restore` | `{ "id", "key"?, "owner"?, "proof" }`, with the `id` of the last answer. **202** `{ "resetKey", "kept", "run" }`: `kept` is the new backup of the site as it was. The server starts again with the backup, and every session has ended. When it could not, `GET /backups` answers with another `run` and says why in `problem`. |
| `POST` | `/erase` | `{ "name", "proof" }`, with the name of the site. **202** `{ "setupToken" }`, and the server starts again, empty. |

### Import

An import is a job. It is read, waits in `review` for a decision, runs, and can be taken back. Needs `manageSchema` and `edit`. Without `publish`, or with `requireApproval` on, everything comes in as drafts.

| Method | Path | Notes |
| --- | --- | --- |
| `GET` | `/sites/{site}/imports` | `{ "imports" }`, newest first, at most 50. |
| `POST` | `/sites/{site}/imports` | `multipart/form-data`: `file` (≤ 512 MiB), optional `site_url`. **201** with the job. **413** above the limit, **409** with ten open imports. |
| `POST` | `/sites/{site}/imports/feed` | `{ "url", "site_url"? }`. **201**. |
| `GET` | `/imports/{id}` | `state` (`reading`, `review`, `running`, `cancelled`, `failed`, `done`, `undoing`, `undone`), `is_undo`, `problem`, `can` with what may be done now, `next` with what is left to do once it is done (`needs_address`, `feeds_wait` with the number of old feeds that lead nowhere until then, `drafts`, `needs_approval`, `planned`, `has_menu`, and `hidden`: `[{ "id", "title", "path" }]`, drafts of pages without which visitors do not find what is online now), and `progress`: for each step `total`, `pending`, `done`, `reused`, `skipped`, `failed`, `undone`, `to_publish`, `published`. The step `file` also says how many of `failed` another site has not given (`away`). |
| `GET` | `/imports/{id}/plan` | What it would make, with `choices`, samples, conflicts, old addresses and `notes`. `redirects` counts the old feeds too, and `feeds_wait` those that need the address of the site first. **409** unless in `review`. |
| `PUT` | `/imports/{id}/choices` | All `choices`, as the plan has them. Returns the new plan. |
| `POST` | `/imports/{id}/run` | Starts it. |
| `POST` | `/imports/{id}/cancel` | Stops it. What is made stays. |
| `POST` | `/imports/{id}/resume` | `{ "skip_missing"? }`. Goes on. `true` leaves out files the old site does not give. Going on with an undo needs what `undo` needs, and gives the same answers. |
| `POST` | `/imports/{id}/files` | For an import that is done: asks another site once more for the files that it has not given. **409** when there are none, or when the export is gone (30 days). |
| `POST` | `/imports/{id}/publish` | Also needs `publish`. Puts online what was public at the old site and came in as drafts, with its dates, and schedules what was planned there. A draft with changes by somebody else since stays one; its entry names them. **409** with `requireApproval` on. |
| `POST` | `/imports/{id}/undo` | Also needs `delete`, and `publish` when visitors see something of it now. Deletes what it made; what people wrote on and moved to the trash stays there. **409** `undo_blocked` with `total` and `blockers: [{ "reason": "edited"\|"published"\|"discussed"\|"added"\|"value"\|"refers", "kind", "id", "title", "trashed" }]` when people have worked with it. With `requireApproval` on it needs an owner's bypass when something of it is live now, whoever put it online. |
| `GET` | `/imports/{id}/entries` | Everything it makes, 100 at a time: `step`, `outcome`, `detail=1` for entries with a remark, `after`. |
| `GET` | `/imports/{id}/report` | What did not come along, once it is done. |
| `DELETE` | `/imports/{id}` | **204**. Forgets the import. What it made stays. |

`POST /import` (needs `manageSchema`) is the older way for a zip of web pages, in one request: multipart `file` (≤ 20 MiB), optional `site_id`. **200** report or **409** duplicate. One at a time; otherwise 503 `busy`. It cannot be taken back as a whole.

### Languages of a site

`GET /sites/{site}` and `PATCH /sites/{site}` have `languages` once a site has more than one: `[{ "lang", "name", "folder", "rtl" }]`, the main one first. An owner sets the others with `PATCH /sites/{site}` `{ "languages": ["pt-BR", "ar"] }`. A language that still has items or translated pages answers **422**. Pages in the folder of a language that comes or goes change theirs with it, so the answer is **409** `pages_change_language` with `language`, `count` and `pages`: `[{ "title", "path" }]`, the first five. Send `"pagesChangeLanguage": true` along when that is right. Pages, items and `GET /pages/{id}` then say their `lang`.

`{lang}` is a language such as `pt-BR`. Reading needs a session, writing `edit`, the menu and forms `publish`.

| Method | Path | Notes |
| --- | --- | --- |
| `GET` | `/sites/{site}/languages/{lang}` | What the main language has, with the state of each translation: `{ "rows": [{ "id", "kind", "title", "path", "own", "state", "texts", "missing", "outdated" }], "next" }`. Query `of`: `pages`, `parts`, `templates` or the id of a collection. `after` takes `next`. |
| `GET` | `/sites/{site}/languages/{lang}/drafts` | The translated pages with something that visitors do not see yet: `{ "pages": [{ "id", "title", "state" }], "more" }`, up to 100. |
| `GET` | `/pages/{id}/languages`, `/items/{id}/languages` | Every version of one page or item. |
| `GET` | `/pages/{id}/languages/{lang}`, `/items/{id}/languages/{lang}` | The original and its translation, text by text: `{ "original", "own", "texts": [{ "key", "text", "now", "seen", "state", "rich", "lines" }], "shared" }`. |
| `POST` | the same | Makes the translation as a draft. `{ "texts": { "<key>": { "text", "seen"? } }, "slug"? }` → **201** |
| `PUT` | the same | `{ "revision", "texts", "slug"?, "layout"? }`, up to 200 texts. An empty text says again what the original says. `seen` is the state of the original that was translated. `"layout": true` arranges the page like its original and keeps the texts. |
| `GET`/`PUT` | `/sites/{site}/menu/{lang}` | `{ "revision", "links"?, "button"?, "footer"? }`. What is absent follows the main language. |
| `PUT` | `/sites/{site}/forms/{id}/words/{lang}` | `{ "title", "fields": [{ "label", "options"? }] }`, in the order of the form. |

## Forms

| Method | Path | Who | Notes |
| --- | --- | --- | --- |
| `GET`/`POST` | `/api/editor/sites/{site}/forms` | session; POST `publish` | `settings` is `null` for everyone but owners, and only owners may send it. POST `{ "title", "fields": [{ "label", "kind": "text"\|"email"\|"textarea"\|"select"\|"checkbox"\|"tel"\|"url"\|"number", "required", "options"? }], "settings"? }` → **201**. Max 30 fields, 100 forms. |
| `PATCH` | `/api/editor/sites/{site}/forms/{id}` | `publish`; `settings` **owner** | `{ "active"?: bool, "settings"? }` → **204**. Secrets are write-only. Blank `resendApiKey`/`smtpPassword` keep the stored value; `clearResendApiKey`/`clearSmtpPassword` clear them. A new `smtpHost`, `smtpPort` or `smtpUsername` clears the stored password unless you send one. `retentionDays` 1–3650, or 0 to keep responses. |
| `DELETE` | `/api/editor/sites/{site}/forms/{id}` | **owner** | Deletes the form and its responses. **204** |
| `GET` | `/api/editor/sites/{site}/messages` | **owner** | What visitors sent through every form, newest first: `{ "messages": [{ "id", "form", "createdAt", "answers", "read" }], "nextBefore", "unread", "mail" }`. `unread` counts the new ones of all forms, up to 100. `mail`: `on` when this person gets a mail for a new message, `off` when they turned it off, `none` when the site sends no mail. `read` is about the person who asks. Query `before` and `form`, batch 25 |
| `POST` | `/api/editor/sites/{site}/messages/read` | **owner** | `{ "ids": [1, 2] }` (up to 500), or `{ "upTo": 2 }` for that one and every older one → **204** |
| `GET` | `/api/editor/sites/{site}/forms/{id}/submissions` | **owner** | `{ "submissions": [{ "id", "createdAt", "answers" }], "nextBefore" }` query `before`, batch 25 |
| `DELETE` | `/api/editor/sites/{site}/forms/{id}/submissions/{submission}` | **owner** | **204** |
| `POST` | `/api/editor/sites/{site}/forms/{id}/submissions/delete` | **owner** | `{ "ids": [1, 2] }` (up to 500) or `{ "all": true }` → `{ "deleted" }` |
| `GET` | `/api/editor/forms/{id}/submissions.csv` | **owner** | CSV. The time a response arrived is in UTC, as `2026-12-22T20:05:52Z`. Formula-injection escaped. Also at `/api/editor/sites/{site}/forms/{id}/submissions.csv`. |
| `GET` | `/forms/{id}` | public | HTML in the theme, menu and language of the published site. 404 if inactive. Hidden honeypot; Turnstile widget when configured. |
| `POST` | `/forms/{id}` | public | `application/x-www-form-urlencoded` `field0`… 320 KiB. Origin or Referer must match configured origins. HTML thank-you; 422 or 429 with the form and what was typed; 403 or 413 when it cannot be accepted; 507 at cap. Honeypot filled → 200 without storing. |

## Analytics

| Method | Path | Who | Notes |
| --- | --- | --- | --- |
| `PUT` | `/api/editor/sites/{site}/metrics` | **owner** | `{ "enabled": bool }` → `{ "enabled", "staticExport" }`. Adds the script to the served site or takes it out. Disabling deletes the opt-in row (and thus public recording). |
| `GET` | `/api/editor/sites/{site}/metrics` | session | `{ "owner", "enabled", "today", "pages", "days", "vitals" }`. Query `days` 7\|30\|90, optional `page`. `vitals.lcp\|inp\|cls`: `{ "n", "p75" }`. |
| `POST` | `/metrics/{site}` | public | `{ "view": "<uuid>", "slug"?, "metric", "value" }`. `metric`: `view` (value `1.0`), `LCP`, `INP` (0–3_600_000), `CLS` (0–100). **204**. 404 if measurement is off. Origin required. Body ≤ 512 bytes. |

## Webhooks and extensions

Prefix: `/api/editor`. Session required. Mutations are **owner** only. Events, headers and signature checks are described in [Webhooks](@/build/webhooks.md#ask-how-publishing-goes).

| Method | Path | Who | Notes |
| --- | --- | --- | --- |
| `GET`/`POST` | `/api/editor/webhooks` | **owner** | List or create. POST `{ "url", "events", "format"?, "secret"?, "enabled"? }` → **201** with `secret`, shown once. `format` is `gesso` (default), `slack` or `discord`. Up to 50. |
| `GET` | `/api/editor/webhooks/events` | **owner** | `{ "events": [name, …] }` |
| `GET`/`PATCH`/`DELETE` | `/api/editor/webhooks/{id}` | **owner** | Read, update, or delete. PATCH `{ "url"?, "events"?, "format"?, "enabled"?, "rotateSecret"? }`. The response has `secret` after a rotation. `url` is returned shortened, as `https://host/…1a2b`; sending that text back keeps the address. |
| `POST` | `/api/editor/webhooks/{id}/test` | **owner** | Sends `webhook.test` now and returns the delivery. |
| `GET` | `/api/editor/webhooks/{id}/deliveries` | **owner** | `{ "deliveries": [{ "id", "event", "status", "responseCode", "error", "attempts", "createdAt", "completedAt", "nextAttemptAt", "canRedeliver", "redeliveryOf" }] }`. `status`: `pending`, `success`, `failed`. |
| `GET` | `/api/editor/webhooks/{id}/deliveries/{delivery}` | **owner** | The same with `payload`. |
| `POST` | `/api/editor/webhooks/{id}/deliveries/{delivery}/redeliver` | **owner** | Sends the same body again. **202**, or **409** while the delivery is still waiting. |
| `GET` | `/api/editor/sites/{site}/extensions` | session | Catalog. `canConfigure` is true only for the owner. |
| `POST` | `/api/editor/sites/{site}/extensions/{id}/install` | **owner** | Install a bundled extension. |
| `POST` | `/api/editor/sites/{site}/extensions/{id}/uninstall` | **owner** | |
| `POST` | `/api/editor/sites/{site}/extensions/{id}/enable` | **owner** | |
| `POST` | `/api/editor/sites/{site}/extensions/{id}/disable` | **owner** | |
| `PUT` | `/api/editor/sites/{site}/extensions/{id}/config` | **owner** | `{ "config": { … } }` |
| `GET`/`POST` | `/api/editor/sites/{site}/addons` | session / **owner** | Add-ons from others. POST `{ "file", "source"? }` installs the file with that SHA-256, sent or loaded before. **201** |
| `POST` | `/api/editor/sites/{site}/addon-file` | **owner** | The bytes of a file. Answers what is in it, and changes nothing. |
| `POST` | `/api/editor/sites/{site}/addon-file/load` | **owner** | `{ "address", "sha256" }`. The same for a file on the web. |
| `DELETE` | `/api/editor/sites/{site}/addons/{id}` | **owner** | **409** while a page has one of its blocks. |
| `GET` | `/api/editor/sites/{site}/addons/{id}/file` | session | Its file, as it came. |
| `POST` | `/api/editor/sites/{site}/addons/{id}/newest` | **owner** | Asks its author's address for the newest version, once. |
| `PUT` | `/api/editor/sites/{site}/addons/{id}/version` | **owner** | `{ "sha256" }` of a version that was here before. |
| `PUT` | `/api/editor/sites/{site}/addons/{id}/program` | **owner** | `{ "isOn", "allowed", "settings" }` |
| `GET`/`POST` | `/api/editor/collections/{id}/addon-files/{addon}/{format}` | session | Entries as a file, or a file whose entries wait as a suggestion. |

## Health and UI

| Method | Path | Notes |
| --- | --- | --- |
| `GET` | `/healthz` | `ok`. No auth, no rate limit, no cookies. |
| `GET` | `/healthz/details` | JSON for a monitor. Same access as `/metrics`. See [Watch over the server](@/run/monitor.md#what-the-answer-says). |
| `GET` | `/metrics` | Prometheus text. Owner session, loopback TCP peer with no `X-Forwarded-For`/`Forwarded`/`X-Real-IP`, or `GESSO_METRICS_TOKEN` (`Authorization: Bearer` or `X-Gesso-Metrics-Token`). Else 401/403. Distinct from `POST /metrics/{site}`. |
| `GET` | `/` | Published `index.html` from `--public-dir` (default `{data_dir}/public`). 307 to `/editor/` until a site is published. |
| `GET` | `/editor/` | Embedded UI. Sets `gesso_csrf` if missing. |

Unknown paths return `{ "error": "not_found" }`.

## Zip import

Owners and editors can `POST /api/editor/import` as `multipart/form-data` with a `file` part (a zip, max 20 MiB) and optional `site_id`. HTML and CSS inside the archive become pages, media, and collections. **Remote URLs are not fetched** (fail closed against SSRF). Local images go through the same media pipeline as uploads. At most one import runs at a time.

A paragraph or heading with links, bold text or other inline markup becomes one rich text block, so the words keep their order. Images and buttons inside a paragraph become blocks of their own at the same place. Markup outside the rich text allowlist is removed and its text stays.

The JSON report lists created `pages`, `collections`, `media`, and `warnings` (`element`, `css`, `asset`, `remote`, `collection`, `link`). Duplicate slugs return 409.
