+++
title = "When something does not work"
description = "Messages and what to do about them."
weight = 61
[extra]
group = "The server"
+++

Look for the words you see. For the log of the server, run Gesso in a terminal or use `docker compose logs`.

| Symptom | Likely cause |
| --- | --- |
| `another Gesso … is already using …` | A server already runs on this data directory. Stop it, or give this one its own `--data-dir`. |
| `this data was last used by a newer Gesso` | The database was upgraded. Install the newer version again, or restore the `pre-upgrade` copy named in the message. |
| Public site is not rebuilt, or `--public-dir` is refused | The folder must be writable and either empty or made by Gesso. Gesso does not write into a folder with other files. |
| 421 on `/editor/` | The host name is not the one in `--origin`. Set `GESSO_ORIGIN` to the address in your browser. |
| Nobody can sign in as owner | `gesso reset-owner` on the server. See [Get back into your account](@/run/lost-access.md#good-to-know). |
| Two-step codes are refused | The clock of the phone or of the server is wrong. Codes from the previous and the next 30 seconds are accepted. |
| Passkey ceremony fails | Origin is `127.0.0.1` or does not match `--origin` / `--rp-id`. Use `localhost` locally. Password sign-in does not need this. |
| Signed in, then immediately signed out | Cookie is `__Host-` and `Secure`. Serve HTTPS, or localhost. |
| 403 `csrf token missing or invalid` | Writes need `x-csrf-token` equal to the `gesso_csrf` cookie (64 hex chars) and `Origin` matching `Host`. |
| 403 `cross-site request blocked` | `Origin` does not match `Host`, or another website loads or links to something that is only for the editor. See [Other websites](@/run/security.md#other-websites). |
| 401 on `/api/editor` | No valid session cookie, or it ended: 7 days after the sign-in or after 3 days without use, unless an owner chose other times. |
| Nobody can sign in with the identity provider | The reason is in the audit log under **Sign-in with the identity provider failed**. An owner who was chosen for it signs in with **Other ways to sign in**. If there is none, run `gesso reset-owner`. |
| 403 `not allowed` | The role lacks the permission. See [Who may do what](@/run/roles.md). |
| 409 `approval_required` | The site requires approval before publishing. Send the change for review. |
| 429 with `Retry-After` | Token bucket empty, or login lockout. `/healthz` should still work. |
| 503 `busy` | Others kept the database busy for ten seconds. Nothing was changed: send it again. The editor does that by itself for edits, and a visitor gets the form back as it was filled in. |
| Log says saved secrets cannot be opened | The process runs with another `GESSO_SECRET`, or `secret.key` is missing. Start with the previous key or enter the secrets again. |
| A webhook does not arrive | Open **Settings → Connections → Webhooks → Deliveries** for the response or error of each attempt, then **Send again**. |
| 507 `insufficient_storage` | The disk of the server is full. Nothing was saved. The published site stays online, also after a restart. Where the database cannot be opened without space, as seen on a Mac with APFS, or where there is no room for the copy that an update makes of it, Gesso shows the published site and answers everything else with 507. Free some space: within about 15 seconds Gesso goes on by itself. Tried on a Mac with full disks of APFS and HFS+, not on Linux. |
| The log says that the data is dated later than now | The clock of the server was ahead, or it is wrong now. Set it. Versions, backups and what is removed go by the time of today. |
| 507 `no_room` | The pictures and files have reached `GESSO_STORAGE_LIMIT_MIB`. Delete some, or raise it. |
| 503 `read_only`, or visitors see a notice | The site is [closed](@/run/close.md#what-the-switches-do), in the settings or with `gesso switch`. |
| No email arrives | **Settings → Connections → Mail** lists failed messages with the error. Private and loopback mail servers are refused, except for the [mail of the server](@/run/mail.md#for-whoever-runs-the-server). |
| AI prompt 422 about suggestions that wait | Keep or undo the AI suggestions on that page. |
| Publish slug refused | Reserved names (`index`, `media`, `con`, …) or invalid slug. |
| Scheduled page did not go live | Process was stopped (it publishes on restart if still due); nobody had approved it by then (schedule becomes `stale`); submitter lost publish permission. The submitter gets a notification with the reason. |
| "The live site was not updated" | The reason is in the message and in **Settings → Live site**. Usually a full disk or a folder the process may not write to. Fix it and choose **Try again**. Gesso also tries again by itself after 30 seconds, 2 minutes and then every 10 minutes, unless only a change to the content can help. After a change of many pages, some can be new while the others are not: the message says so. |
| No sitemap, no canonical links | The site has no public address. Set it under **Settings** or with `GESSO_SITE_URL`. |
| Static export missing pages | Only **published** snapshots are written. Publish in the editor first. |
| Public API 404 | No site matches `GESSO_PUBLIC_SITE` / `Host`, or several sites exist and none match. |
| GraphQL `__schema` empty errors | Introspection is off unless `--graphql-introspection`. |
| Image 422 | Over `--media-max-bytes`, `--media-max-pixels`, or a memory budget that you set. |
| Forms collect nothing on the CDN | Hosted forms POST to the Gesso process, not the static folder. |

## Still stuck?

[Ask on GitHub](https://github.com/gessocms/gessocms/issues). Say which version you have (`gesso --version`), what you did, what you expected and what the log says. Leave out passwords, keys and the addresses of your visitors.
