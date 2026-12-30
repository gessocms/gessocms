+++
title = "Security"
description = "A checklist before anybody else can reach your Gesso, and what the program does by itself."
weight = 62
[extra]
group = "The server"
+++

## Before others can reach it

1. Give the website and the editor a name each, such as `www.example.com` and `cms.example.com`. Both may lead to Gesso: visitors get the finished files, and the editor answers only at its own name. [Put your site on the internet](@/run/internet.md) has the rules for the web server, which also hide the addresses of the editor from the website. If you want no program between visitors and files, [serve the finished folder](@/run/proxy.md#serve-the-finished-folder) or [send it to a host](@/run/hosts.md).
2. Terminate TLS at Caddy or Nginx. Session cookie is `__Host-gesso_session` (`Secure`, `HttpOnly`, `SameSite=Lax`, no `Domain`).
3. Keep `--addr` on loopback. Put a reverse proxy you control in front and set `GESSO_TRUSTED_PROXY` to the TCP peer Gesso sees (comma-separated IPs and CIDR ranges). Typical value: `127.0.0.1`.
4. Set `GESSO_ORIGIN` to the public `https://` editor hostname. Set `GESSO_RP_ID` to the same host or a parent domain of it, which Gesso checks at the start. Passkeys belong to it: changing it later makes all of them useless.
5. Leave `--graphql-introspection` off.
6. Set a unique `GESSO_SECRET` (≥16 characters) and keep a copy somewhere other than `/data`. Without it Gesso generates a key in the data directory; copy that file instead. A different key cannot open the saved secrets, two-step sign-in included.
7. Run the image read-only, `--cap-drop ALL`, `no-new-privileges`, uid 65532, `/data` on a volume. Give the volume a name. Map the host port to `127.0.0.1` until the proxy is in place.
8. Rate-limit `POST /forms/{id}` and `POST /metrics/{site}` at the proxy. They are public.
9. Hosted forms always have a hidden field that catches simple bots. Add Turnstile in the settings of the form if that is not enough. Extra bot controls on the proxy still help.
10. Serve the public site and the editor on different hostnames if you add a third-party analytics service or scripts of other services. On a shared hostname its script runs on the editor's origin; the policy keeps it from calling the editor API, but separate hostnames are stronger. Honor consent before you turn analytics on.
11. Backup `gesso.db` (and WAL) plus `media/` together. Test a restore. See [Back up and restore](@/run/backup.md).
12. If more than one person edits, turn on **Require approval before publishing** and give people the narrowest role that works. See [Who may do what](@/run/roles.md).
13. Store the recovery key offline. Turn on two-step sign-in or add a passkey, then require it for owners under **Settings → People**.
14. Invite teammates only over the production HTTPS origin, never a localhost token.
15. Keep `GET /metrics` and `GET /healthz/details` off the public internet, or set `GESSO_METRICS_TOKEN` (16+ characters) and scrape with that bearer token. Direct loopback scrapes (no `X-Forwarded-For`, `Forwarded`, or `X-Real-IP`) that ask for `localhost`, a loopback address or the host of `GESSO_ORIGIN`, and sessions of people who may change the settings also work.
16. Hear of security fixes. [Update Gesso](@/run/update.md#hear-of-a-new-version) says how.

## Report a hole

Do not open a public issue for a security problem.

Use GitHub's private vulnerability reporting: [report a vulnerability](https://github.com/gessocms/gessocms/security/advisories/new). Only maintainers can see it.

Include what you found, how to reproduce it, the version or commit, and what an attacker could do. If you want credit, say how you would like to be named.

## What is true today

Where this page says **owner**, it means the owners, and people with a [role of your own](@/run/roles.md) that was given the same right. These stay with owners whatever a role says: backups, erasing, the identity provider, support access, the AI key of the team, the rules for sign-in, and the roles themselves.

Email and password accounts, optional WebAuthn passkeys, CSRF, CSP, rate limits, lockout, media re-encoding, zip import, AI suggestions, static publish, [first-party extensions](@/run/addons.md#the-tools-that-come-with-gesso), add-ons of other people, the public content API and the write API are in the binary. AI calls leave the machine only for an official provider host, a public HTTPS custom endpoint, or — when `--allow-local-ai` is set — a loopback/LAN OpenAI-compatible server. A loopback test origin can also be set in process config. Stored secrets are encrypted, see [Secrets at rest](#secrets-at-rest).

| Fact | Why it matters |
| --- | --- |
| Default listen address is `127.0.0.1:4848`. | A local `cargo run` is not reachable from other hosts unless you pass `--addr`. |
| Docker sets `GESSO_ADDR=0.0.0.0:4848`. | Needed so `-p` works. Keep the published port on `127.0.0.1` (see [Install Gesso](@/run/install.md)) unless a proxy you control sits in front. First-run owner setup then requires `GESSO_SETUP_TOKEN` or the one-time token printed at startup. |
| First-run setup is not first-come, first-served. | Only a browser on the same computer may set up without a token, and only when the bind is loopback **and** `--origin` is localhost. A request that came through a proxy or tunnel does not count as local. Everyone else needs the token from the terminal, or `GESSO_SETUP_TOKEN`. |
| The editor and its API answer only to the host name in `--origin` and to loopback names. | A website cannot point its own DNS name at your Gesso and read it through your browser (DNS rebinding). Other names get 421, and so does everything else that no other name may ask for. They use up nothing of the visitor's own share of requests. The public site, answers to its forms, page views, the content API, the write API and the brand network answer at every name. None of them knows anybody by a cookie. |
| The data directory is private (`0700`, database files `0600`) on Linux and macOS. | Other accounts on the computer cannot read drafts, sessions or password hashes. |
| Sessions, five ready-made roles and roles of your own built from named permissions, Argon2id passwords, two-step sign-in. | Editor APIs return 401 until you sign in and 403 without the needed permission. Of the ready-made roles, only the owner reaches people, mail, webhooks, add-ons, deploys, backups, form responses and the audit log. |
| Saved passwords, API keys and signing secrets are encrypted. | A copy of the database or a normal backup does not reveal them. The key is kept apart from both. |
| CSRF token on editor mutations; the CSP of the editor has no `unsafe-inline`. | Cross-site POST and injected inline script are the cheap browser paths. |
| Each published site has its own CSP. | It allows the players, fonts and analytics services that the site uses, and what an owner let in from other services. Some analytics services need all their subdomains, and one picture from another website allows pictures from any https address. A site with none of these allows nothing from outside. Scripts of Gesso run only on sites that need them, see [below](#editor-and-api-in-the-binary). |
| SQLite is created on first start, foreign keys on. | No network database to expose. The file is the data. |
| Every crate of Gesso is `#![forbid(unsafe_code)]` in release builds, the one that reads uploaded pictures too. A test looks at each. | No `unsafe` in production code. Dependencies still have their own rules. |
| AGPL-3.0-only, lockfiles committed, CI on every PR. | Builds are reproducible enough to inspect. |

`/healthz` returning `ok` is intentional and unauthenticated. It does not include version, config, or database paths. Keep it that way.

## Accounts

Sign-up and sign-in use email and a password (at least 15 characters). Passwords use salted Argon2id hashes. Gesso limits concurrent hashing work to four jobs per server process and applies login backoff in memory.

**A new password by mail.** Where the site can send mail, the sign-in page offers **Forgot your password?**. The link works once, for one hour. The page gives the same answer for every address. One account gets at most one such mail a minute and five an hour. The new password signs out every browser, a second mail says that it was changed, and two-step sign-in stays on. So whoever reads the mail of somebody who signs in with a password alone can get into the account. Owners can switch this off, see [Get back into your account](@/run/lost-access.md#good-to-know).

Two-step sign-in adds a TOTP code to the password, with ten one-time recovery codes. The shared key is stored [encrypted](#secrets-at-rest); codes cannot be used twice. Owners can require it per role. The rule is checked on every request, so it also covers people who are signed in already. A session remembers whether it began with a second step, and the keys and app connections made in it are no stronger. See [Protect your account](@/run/sign-in.md#passwords-and-sessions).

A request that changes something is checked when it arrives and again when all of it is there, which can be much later for a slow connection or a large file. A long upload is checked on the way too. Changes made in somebody's name ask a last time inside the write itself. Somebody who is signed out, removed or given another role in between changes nothing any more. A test reads the source of Gesso for writes in somebody's name that do not ask.

A recovery key contains 256 random bits. The database stores its SHA-256 digest. Resetting the password replaces the key and revokes all sessions in one transaction.

Owners can make a one-time reset link for a member. Somebody with the right to manage the team can do that too, but not for a person who may do more than they. And `gesso reset-owner` makes one for an owner on the server. The database stores the SHA-256 digest of the link's key. The key is in the part of the address after `#`, which browsers do not send, so it does not appear in proxy logs. Any change of the password ends a link that was not used, and so does the end of the access of the owner who made it. Owners see open links under **Settings → People**.

WebAuthn passkeys are optional under **Account → Passkeys**. The first passkey on a password account requires the current password (or a fresh assertion); a session cookie alone is not enough. Adding or removing extra keys requires a fresh passkey assertion bound to the current session. You cannot disable the password with zero passkeys remaining. Removing a key revokes other sessions. If you enroll passkeys, set `GESSO_RP_ID` before the first one; changing it later makes those passkeys useless.

Before you sign in, the server says whether it is set up, whether that needs a token, and which ways there are to sign in and to get a new password. It also gives a number from 0 to 4095 for [the brush](@/run/first-site.md#the-brush) on the sign-in page. The number is worked out from the site name, and one name in about 4,096 gives the same number. Nobody can read the name from it, but somebody who guesses a name can see whether it might be right. The code that draws the brush never gets what you type.

**Account → Devices** lists sessions by a separate random identifier. Browser and platform labels come from the user agent at sign-in and can be inaccurate. They are never used for authentication.

**Sign in with an identity provider** uses the authorization code flow with PKCE, `state` and `nonce`. An answer counts once, for ten minutes, and only in the browser that asked: `nonce` and PKCE verifier are worked out from a random cookie, so a copy of the database completes no sign-in. The ID token must be signed with a key the provider publishes at that moment, with an asymmetric algorithm; `none` and `HS256` are never accepted. Issuer, audience, authorized party, nonce and times are checked, and the `iss` in the answer when the provider sends one. The client secret is encrypted like other credentials and is never sent to another issuer. Nobody gets the account of somebody else through an email address, unless an owner allows it for addresses the provider has checked, and never that of an owner.

## Threat model

The editor, the static publish output, and the public content API are real today.

| Surface | Who | What we assume | Goal |
| --- | --- | --- | --- |
| Process + SQLite file | Anyone with local filesystem or Docker volume access | They own the data | Disk permissions and the volume, not app auth, are the boundary |
| Editor HTTP | Browser users, anyone who can reach `--addr` | Hostile if reachable | Passwords, optional passkeys, CSRF, CSP, lockout |
| Published site | The public | Hostile | Finished files, also when Gesso itself gives them out: nothing is worked out for a visitor and no draft is read |
| Preview links (`/_preview/`) | Anyone who has the address | Passed on or guessed | 256-bit secret, stored as a hash and left out of the request log. An end date, an optional password with a limit on tries, `noindex`, no referrer to other sites. Checked again after a request has waited for its turn. Limits for each link on comments and on people waiting. One draft, or the whole draft site if somebody who may publish chose that |
| Content API | The public | Hostile, read-only | No mutations; no private drafts. REST `/api/v1` and GraphQL `/graphql` |
| Write API (`/api/v1/manage`) | Programs with a key | Key copied or leaked | Keys are stored as hashes. Each has rights of its own and can never do more than its person may at that moment. Limits per minute for each key, no cookies. A key with the right to publish changes the live site, so keep it like a password |
| AI apps (`/mcp`) | Apps that a person connected | A text that misleads the app, a stolen token | A level that the person chose: look, suggest, or publish what a person kept. See [connected AI apps](#editor-and-api-in-the-binary) |
| Outbound fetch (AI) | The server, tricked by a URL | SSRF, data exfil | Official hosts or a saved custom HTTPS URL; public addresses only unless `--allow-local-ai`; no redirects |
| Outbound fetch (other sites) | The server, tricked by an address | SSRF, a key that leaks | Owner-only settings; the same rules as for the identity provider; the key can only read, is sealed, and is never shown again |
| One sign-in for other sites | An account of the agency that was taken over | Access to clients | A list of people for each site; one address for answers; codes that work once for a minute; the client decides the role; both write it down |
| Outbound fetch (identity provider) | The server, tricked by an issuer | SSRF, forged sign-ins | Owner-only settings; HTTPS and public addresses only unless `--allow-local-sso`; no redirects; size and time limits; the checks above |
| Outbound fetch (import) | The server, tricked by an export or a feed | SSRF, data exfil | Files of an import only from the hosts the person confirmed. A feed, a WordPress site and the comparison with the old page start at the address they entered, and may lead to other public addresses. Never a private address, checked again for every redirect. Size and time limits; files are checked like uploads |
| Every other outbound fetch, [listed below](#requests-to-other-servers) | The server, tricked by an address | SSRF, data exfil | Fixed hosts, or public addresses only, looked up right before each connection. Exceptions are a mail server that the operator set, and locations with `--brand-local` |
| Hosted forms | Anyone with the public form URL | Hostile POST | Origin check, a hidden field for bots, size limits, rate limits, optional Turnstile. More bot controls belong on the proxy |

Whoever writes an [add-on](@/run/addons.md) is not trusted. Its blocks are data: a template with a checked list of elements and attributes, values that are always escaped, and styles that reach only the block and load nothing. Its program is a WebAssembly module without imports in an interpreter, so it has no files, no network, no clock and no accounts, and each call has a limit for work, time and memory. An owner allows each thing it may do. Native plugins are out of scope. First-party extensions are compiled into the binary.

## Requests to other servers

The server contacts nobody unless somebody set up or asked for one of these. `gesso --demo` makes none of them.

| What | Where to | When |
| --- | --- | --- |
| AI | The provider you chose, or your own https address | Somebody uses AI, or tests the key |
| Sign-in with an identity provider | The provider that an owner entered | Somebody signs in, or an owner saves the settings |
| Mail | The mail server you entered, or Resend | Mail is sent |
| Turnstile | Cloudflare. It gets the address of the visitor | Somebody answers a form that has it |
| Webhooks | The addresses you entered, http or https | Something happens that they ask for |
| Deploys and build hooks | Cloudflare, Netlify, your storage or your hook | Somebody publishes or presses the button |
| Import | See [Data in and data out](#data-in-and-data-out) | Somebody runs an import or compares a page with the old one |
| Web fonts | Google Fonts, Bunny Fonts or Fontshare | Somebody saves a font |
| Add-ons | The address you entered, within `--addon-hosts` | Somebody loads one or looks for its newest version |
| AI apps | The address that describes the app | A signed-in person opens the page that connects it |
| Pictures and files that an app suggests | The address in the suggestion | A person asks to see the picture, or keeps the suggestion |
| The address of your own site | Your `GESSO_ORIGIN` | Somebody opens the page that connects apps |
| New versions of Gesso | `github.com`, for the [list of releases](@/run/update.md#hear-of-a-new-version) | Once a day, if an owner switched it on. It is off until then |
| Brand network | Head office and its locations | The network is set up |
| Other sites | The addresses that an owner entered | Somebody looks at the list of [other sites](@/run/agency.md) |

All of them go through one place in the program, and a test reads the source for connections that do not. One is left out on purpose: `gesso --healthcheck` asks the Gesso on the same computer whether it runs.

Some commands are clients of a Gesso that runs, on this computer or elsewhere. `gesso content`, `schema`, `media`, `promote`, `types` and `mcp` contact the address that you give them with `--url`, or that they have saved, and send it your API key. They are not in the table.

 An address that somebody entered has to be public. `--allow-local-ai`, `--allow-local-sso` and `--brand-local` make an exception for one of them each, and so does a mail server that is set where Gesso is started.

## Other websites

Any website can make the browser of its visitor send requests to your Gesso: pictures, scripts, frames, forms, pop-ups. Those come from the same address as the person's own work, so they could use up the limits that person needs to sign in or to save.

Browsers say which requests another website caused (`Sec-Fetch-Site`, or `Origin`), and a page cannot change that. Gesso uses it in two ways:

- **The editor, sign-in and every address under `/api/` except the public content API turn them away** before anything is counted or read. So does every address that nobody serves. Links still work to the editor and back from an identity provider.
- **What they may have is counted apart**: published pages, media, hosted forms, the public API, and the files of the editor. Links have a share of their own too. When a website keeps opening links to your editor, people who follow a link see a page with **try again**, and that works at once.

| Limit | Shared by | Can another website use it up? |
| --- | --- | --- |
| Editor and sign-in, per IP | People at one address | No. Only the share for links |
| Files of the editor, published pages, media, hosted forms, per IP | People at one address | Only the share for what other websites load. The canvas of the editor and pages that show your media elsewhere use it as well. It allows 1000 requests per second |
| Answers to hosted forms, per IP | People at one address | Not for forms on your own site. A form somebody sends from a page on another host counts as a link |
| Page views, per IP | People at one address | No |
| Public API, per IP | People at one address | Only the share for other websites. Every website that uses the API in a browser has that share |
| Public API, two to four answers worked out at once, by the number of processor cores | Everybody | Each visitor can add no more than the limit per IP |
| Locks for wrong passwords, open sign-ins, places for checking a password, jobs, exports | See [Lockout](@/run/sign-in.md#lockout) | No. They need a request with a CSRF token or a session, or come from a page of Gesso |
| 1024 connections | Everybody | Each visitor adds as many as the browser opens for one host. Those without a request [make room](@/run/monitor.md#many-visitors-without-a-proxy) for new ones when places get short |

Older browsers send neither header with a picture or a frame. They are not turned away. A browser that opened the editor before is recognised by the cookies of Gesso, which browsers do not send with what another website loads (`SameSite=Lax`). One that never did shares a limit of its own with programs that say nothing, so a hostile page can delay its first visit, but nobody else's. In these browsers links cannot be told from typed addresses.

Another host of your own domain, such as `www.example.com` beside `cms.example.com`, counts as another website too. Limits do not stop somebody who sends requests from the same address with a program of their own; put a proxy in front for that.

## What we are not defending against yet

- A local user who can read the whole data directory or the Docker volume. It holds both the database and, unless you set `GESSO_SECRET`, the key.
- Anyone who can already run processes as the `gesso` user.
- Physical access, compromised build machines, or a malicious crate on crates.io (beyond pinning `Cargo.lock` and watching CI).

## Why static publish is the main control

Visitors get HTML, CSS, and images from the managed public directory (`/` on the process, or a zip / `gesso publish --out` you deploy elsewhere). `/editor/` and `/api/` stay on the process. Deploys talk only to Cloudflare or Netlify, or to the storage or build hook whose address you entered, which has to be public (no private, loopback, or metadata addresses). The `gesso` process is for editors, hosted forms, and the content API.

How far this helps depends on who gives out the files. When a host or a web server serves only the folder, visitors never reach the program. In [the deployment that we recommend](@/run/internet.md), Gesso gives out the files itself: no page is worked out for a visitor, but a hole in the program could be reached at the address of the website too. [Keep the editor away from the website](@/run/internet.md#keep-the-editor-away-from-the-website) has the ways to separate them.

Do not let the internet reach the port of Gesso without a proxy you control.

## Uploaded files

The media library decides by what is in a file. Web pages, scripts, XML, archives, programs and Office files with macros are refused whatever their name says. SVG images are rebuilt from a list of allowed elements, and photos are encoded again. Every other file is stored as it is and is never treated as part of a page: it is sent with its exact type, `nosniff`, and a policy that gives it an origin of its own without scripts or network access. PDF, audio and video open in the browser's own viewer. Text, CSV, captions and Office documents are only offered as downloads. Office documents and PDF files can still carry something that their own program would open, so take them from people you trust.

## Editor and API in the binary

**Passwords, optional passkeys, sessions, roles.** Passwords are Argon2id. Passkeys keep a secret on the device. Sessions are random tokens stored as hashes, with expiry. Every address asks for a named permission. A few, such as backups and the identity provider, ask for an owner.

**CSRF tokens on editor mutations.** Cookie sessions plus cross-site POST is the classic browser CSRF path. Mutations under `/api/editor/` need a token the attacker cannot read. What another site loads from the editor or its API in a visitor's browser, a picture or a frame for example, is refused by its `Sec-Fetch` headers before it counts toward any limit. Links to the editor work.

**Content-Security-Policy with no inline scripts.** The editor is a static bundle. `unsafe-inline` is not used. The canvas is a separate sandboxed document with its own policy. It may load images and a web font stylesheet from other sites, as your page does, but its one script and one inline style are allowed only by hashes written when the editor is built, so a new inline script still does not run.

**A policy per published site.** Gesso works it out from the published content and sends it with the pages. Only what published pages show counts: a video in a draft allows nothing. The policy is one for the whole site, so once one page shows a video, its player is allowed on every page. Scripts are off unless the site has measurements, a search box, a choice between light and dark, a location finder an analytics service, a script host that an owner named, or code for the head of every page. A form with Turnstile allows Cloudflare's script on its page. Inline scripts run only by hash. Inline styles are allowed on published pages, because the design of a page is made of them. The same policy is in `_headers` for other hosts; see [Behind Caddy, nginx or a tunnel](@/run/proxy.md#security-headers-and-compression).

**Rate limits per IP and per account, login lockout.** Visitors reading the published site do not use the budget of the editor and sign-in. Lockout counts failures by address, and separately for browsers an account signed in with before and for holders of a valid link, so strangers cannot lock people out of the browsers they use. Work that costs something, such as checking a password or an answer of the identity provider, has a few places. One caller gets two of them, and some are kept for known callers. Anonymous form posts and Web Vitals ingest use a tighter dedicated bucket, plus a per-IP per-form bucket. Hosted forms keep existing leads: a new response is refused with 507 when the form hits its cap (default 100,000, configurable). A hidden honeypot drops bot posts without storing them. Optional Cloudflare Turnstile is verified server-side when configured.

**Required approval.** With the site setting on, no single person can change the live site, whichever route they use. An approval is bound to a hash of the reviewed content. Only owners, and roles that were given this right, can skip it, with a reason that is logged. See [Who may do what](@/run/roles.md).

**Waiting mail is checked again.** While a mail server is down, a notification can wait for hours. Right before it goes out, Gesso looks whether its member still has an account, may still see what it is about and still wants to hear of it. Otherwise it is dropped, and what waited for a removed member is deleted with the account.

**Mail settings cannot be redirected.** Mail, Turnstile and origin settings are for owners and hidden from everyone else. Changing the host, port or username of a mail server clears the saved password, so it is never sent to another server.

**Code from other services stays apart.** Off by default, and only an owner can change it; each change is in the activity with its hosts. Pasted code is a file of its own in a sandboxed frame without an origin: it cannot read the page, its cookies or the editor, and its policy names only the hosts written beside it. A page of another service is framed at its own address, never at the one of the website or the editor. Scripts on the pages themselves need a host that an owner named, never run inline, and are left out where the website has the address of the editor. See [Code from other services](@/build/outside-code.md).

**Rich text is cleaned by one list.** `crates/gesso-render/src/richtext.json` names every element and attribute rich text may have. The server applies it when an item is saved, again when a page is rendered, and again before the public API returns a value, so content stored by an older version is covered too. The writing editor reads the same file. Scripts, event handlers, styles, frames, `javascript:` and `data:` links, and pictures from other sites do not pass. An embed is stored as an address, and only known providers become a frame.

**Connected AI apps.** An app gets its own token after a signed-in person agreed on a page of the editor, which no other site can show in a frame. Codes work once, for five minutes, and only with the PKCE secret of the app that asked. Tokens are stored as hashes and are good for `/mcp` only; cookies are ignored there. Every call checks the rights the person has at that moment. Refresh tokens change with each use, and an old one that comes back later than a minute after that ends the connection. Opening the link of an app never sends the browser on by itself: the page shows the host to go back to, and only a button leads there. A new app or key is announced to its person, and the screens that end other sessions offer to end apps and keys as well. The document an app describes itself with is fetched with the same address checks as other outgoing requests, and only once somebody signed in has opened the page, one at a time for each person. Each connection has limits per minute and per day. Owners see every connection and can end it. See [Work with Claude or ChatGPT](@/write/claude.md).

**Audit log.** Sign-ins, roles, settings, content, publishing, reviews, exports, webhooks and deploys, with the person and the client address. Owners read, filter and export it under **Settings → Activity → Audit log**. Useful after an incident; not a preventative control.

## Secrets at rest

Mail passwords, Resend and Turnstile keys, the shared keys of two-step sign-in, the client secret of the identity provider, webhook signing secrets, the addresses of webhooks and build hooks, deploy credentials, AI keys, the keys of [other sites](@/run/agency.md) and the one with which people sign in there, the signing key of a head office and the key with which a location speaks to it are encrypted with ChaCha20-Poly1305. Each kind uses its own key, derived with HKDF-SHA256 from the server key, and each value is bound to the record it belongs to. The API never returns them; it only says whether one is saved. A webhook secret is shown once, when it is created or replaced. Of an address, which often contains a token, the editor and the API show only the host and at most the last four characters.

The server key is `GESSO_SECRET` when you set it. Otherwise Gesso creates `{data_dir}/secret.key` on first start, readable only by its own user. Backups leave that file out, so keep a copy somewhere safe. There are two exceptions. `gesso backup --include-key`, run on the server, puts the file into the backup. And a backup [for another server](@/run/move.md), which an owner makes after showing a password or passkey, holds a key for the saved passwords in it, never `GESSO_SECRET` itself. Whoever has one of these two can open the secrets in it, so keep them like a password.

- **Upgrading.** Secrets that an older version stored as plain text are encrypted on the first start. The database file is then written anew once, so no old copy stays in unused parts of it. That needs free disk space of about the size of the database; if it fails, the log says so and the next start tries again. Copies made before that still hold the secrets as plain text: your own backups, and the `backups/pre-upgrade-<date>-schema<N>.db` files that Gesso writes before an upgrade. The log names those files. Once the new version works for you, delete the copies, or replace the passwords, keys and addresses in question.
- **Setting `GESSO_SECRET` later.** On the next start everything that used `secret.key` is encrypted again with the new secret. Keep the file in place for that start.
- **Losing the key.** The site and its content are unaffected. The log reports how many secrets cannot be opened, and you enter them again. People with two-step sign-in use a recovery code or `gesso reset-owner --remove-two-factor`, and locations are connected to their head office again.

## Data in and data out

**Brand network.** Off by default. Head office tells its locations only that there is something new. A location fetches from one address, the one in its invitation: only https to a public address, unless the process is started with `--brand-local`, and without following redirects. It takes over only a list that is signed with the Ed25519 key of its head office, names this location, answers its own question and has a higher number than the last one. What the list names has to match its SHA-256, is checked like an edit and cannot hold scripts, head tags or statistics. Invitations are for one use and seven days. See [What is checked](@/run/brand-network.md#what-is-checked).

**Egress allowlist for AI.** In the binary. A prompt is sent only to the official host for the saved provider, or to a configured custom OpenAI-compatible URL, after DNS is resolved. Private, loopback, link-local, metadata and other special-purpose addresses are rejected. Redirects are not followed. `--allow-local-ai` / `GESSO_ALLOW_LOCAL_AI` opts a self-hosted process into loopback and RFC1918 LAN for custom endpoints only; metadata and link-local stay blocked. `GESSO_AI_TEST_BASE_URL` can point tests at a loopback mock; an HTTP request cannot set it.

**Import.** An import does fetch from other websites: the pictures and files that an export names, a feed, or the public pages of a WordPress site. It asks only hosts that a person confirmed or addresses they entered, and only public addresses, checked again for every redirect. Files are checked like uploads. See [All about importing](@/run/import.md).

**Web fonts.** Saving a web font fetches its stylesheet and files from Google Fonts, Bunny Fonts or Fontshare, over HTTPS, with the same address checks. Only WOFF2 files and checked `@font-face` values are kept. Adobe does not allow copies of its fonts, so the browsers of visitors load those from Adobe. If a font cannot be fetched, pages link to its service until it can, and the editor says so.

**Upload validation by sniffed content type and size; re-encode images.** Do not trust `Content-Type` or the file extension. Re-encoding images strips polyglot payloads that are both a JPEG and HTML. Store by content hash so two uploads of the same bytes collapse.

**AI never applies a change by itself.** A proposal is a `changes` row with `source = ai` and `status = proposed`. The user keeps or undoes it. A stolen key of an AI provider is not enough to change a site. Bring-your-own-key: the key stays on the operator's server; it is not sent to a Gesso-hosted proxy.

## Plugins and releases

**First-party extensions are compiled in.** There is no store, and no native `.so` / `.dll` path.

**Add-ons are checked twice.** An owner picks a file or gives an address with the SHA-256 the file has to have, sees what it brings, and installs exactly that file. Nothing is loaded without a click, private addresses are refused, and `--addon-hosts` limits where a file may come from. An SHA-256 says that the file is the one its author meant. It does not say that the author means well. What a program gives back is checked as well: it cannot add a script, a form or a frame to a page, and new or changed entries wait for a person. `--no-addon-programs` turns all programs off.

**Signed releases, from the first one on.** A `v*` tag builds Linux (`x86_64`, `aarch64`), macOS (`aarch64`, `x86_64`) and Windows (`x86_64`) binaries and an image for two architectures. Only a commit of `main` is released, and a program that was published is never replaced. Only the checksums and their signature are, when a system is added to a release later. Every binary is started, backed up and restored on its own system before it is published, the one for Intel Macs through Rosetta. The release workflow signs `SHA256SUMS` and the image, adds attestations of where they were built, and a list of the crates and npm packages that are inside (`gesso.cdx.json`). The standard library of Rust and, on Linux, the C library musl are not in that list. `install.sh` always checks the checksum, which catches a broken download. With [cosign](https://docs.sigstore.dev) installed it also checks the signature, which catches a release somebody replaced. See [Install Gesso](@/run/install.md#check-a-download).

## Docker hardening

The image is built to shrink what a container break buys.

| Property | How | Residual risk |
| --- | --- | --- |
| No shell | `distroless/static`, `ENTRYPOINT` JSON | An RCE still runs as the `gesso` process |
| No libc in the image | musl-static binary | musl bugs instead of glibc; supply chain is the builder, not the runtime |
| Non-root | uid 65532 (`nonroot`) | Root in the container is not required to bind 4848 |
| Read-only rootfs | `--read-only`; SQLite and temp on `/data` | Give the volume for `/data` a name. Without one Docker makes a volume without a name, and the site is easily lost with the container |
| Dropped capabilities | `--cap-drop ALL`, `no-new-privileges` | Still needs `NET_BIND` if you ever bind :80; we use 4848 |
| Binary not writable | `/gesso` owned by root, executed by nonroot | A write to the volume cannot replace the binary |
| Health check | `gesso --healthcheck` GETs `/healthz` on loopback | Distroless has no curl; the binary probes itself |

Recommended run flags are on [Install Gesso](@/run/install.md). A compose file that publishes `4848:4848` without `127.0.0.1` still exposes the editor; put a proxy in front if that is not what you want.

The image `HEALTHCHECK` runs `/gesso --healthcheck` (exec form, no shell). That process GETs `/healthz` on loopback and exits 0 only if the body is `ok`.

## What we will not do

- Broker AI keys through a Gesso-operated service.
- Load native plugins (`.so` / `.dll`) into the process.
- Ship a default that binds `0.0.0.0` outside Docker. Docker is the exception, and the docs keep `-p 127.0.0.1:…`.
- Put secrets in the image. `GESSO_*` comes from the environment or flags at run time.

## Supply chain

- `Cargo.lock` and `editor/package-lock.json` are committed. CI builds `--locked`.
- A tagged release publishes binaries, checksums, and `ghcr.io/gessocms/gessocms` for `linux/amd64` and `linux/arm64`.
- The docs site is static HTML and CSS plus small scripts of its own, for search, copy buttons and the list of pages. CSP allows `'self'` scripts and fonts, plus Cloudflare Web Analytics.

Proxy examples: [Behind Caddy, nginx or a tunnel](@/run/proxy.md). Operations: [Back up and restore](@/run/backup.md).

If you find a hole in this story, use the private advisory form, not a public issue.
