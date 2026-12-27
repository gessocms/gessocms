+++
title = "Move to another server"
description = "From your computer to a server, or from one server to the next, with everything in one file."
weight = 57
[extra]
picture = "The first screen of a new server, with the file of the old one chosen"
caption = "Gesso shows what is in the file before anything happens."
group = "The server"
+++

1. On the old server, open **Settings → Site** and turn on **Nobody can change anything**, so that nothing is lost on the way.
2. Open **Settings → Backups** and choose **Make a backup for another server**. It asks for your password or passkey, because the file has the key to the saved passwords in it. Keep it like a password, and delete it afterwards.
3. Start Gesso on the new server with an empty data directory. On its first screen, choose **Move a site here from another server** and pick the file. Gesso checks it and shows what is in it before anything happens.
4. Choose **Move it here**. Gesso puts the site in place and starts again, which takes a moment. Sign in with the password you had.
5. Under **Settings → Site**, correct the public address if it has changed.
6. On the old server, [delete everything](@/run/close.md#delete-everything). That works while it is closed. Or leave it closed, which costs next to nothing. Do not open it again: what was planned there would go live there too, and it would send the site to the same hosts and webhooks as the new one.

<!-- picture -->

## If it went wrong

If something goes wrong while the site is put in place, or Gesso does not start with it, the server is as it was before and says so on the first screen. A key in the backup that is damaged or opens nothing is left out: the server keeps its own, and the first screen asks for the right one. The backup is not unpacked any further than the [storage limit](@/run/monitor.md#limits) and the free space on the disk allow.

- **The file is too large for the web server in front.** Raise its limit for `/api/auth/move`, or copy the file to the server and use [`gesso restore`](@/run/backup.md#get-everything-back).
- **It asks for a key.** The backup was made without one. Enter the content of `secret.key` or the value of `GESSO_SECRET` of the old server.

## What comes along

| Comes along | Does not |
| --- | --- |
| Pages, drafts, versions, also the hourly ones, posts, templates, forms and their messages | Sessions: everybody signs in again |
| [**Suggestions**](@/write/claude.md) that wait, and what was decided about others | A file that an app had not sent yet: discard that part, or connect the app again and ask for a new suggestion |
| Pictures and files | Passkeys, when the host name of the editor changes. A passkey belongs to one host name. People sign in with their password and add a new one. |
| People, roles, passwords, recovery keys, two-step sign-in | Open invitations, reset links, preview links, links for support, connected AI apps and keys |
| Saved passwords for mail, hosts and webhooks, everybody's own AI key and the one of the team, and what they used each month | `GESSO_SECRET` and every other variable or flag: set them on the new server |
| The audit log | Backups that are on the old server, and the read-only switch |
| The [locations](@/run/brand-network.md) of a head office, and its key | The connection of a location to its head office: connect again with a new invitation |
| Planned pages whose time is still to come | Mail and webhooks that were waiting, and plans whose time has passed |

## Good to know

- **Hosts and webhooks come along too.** The new server sends the site to the same places as the old one. Do not let both run with changes going live.
- **A backup without the key** works as well. The first screen then asks for the key: the content of `secret.key`, or the value of `GESSO_SECRET`, of the old server. Without it, you enter saved passwords again, and nobody can use the codes of their app any more. Then choose an owner on that screen: that person comes in without a code and chooses a new password, and gives the others a [reset link](@/run/lost-access.md#good-to-know) that also turns off two-step sign-in.
- **When no owner has a password**, only passkeys, and the host name changes, choose an owner on the same screen. That person chooses a new password next. Whoever is at the first screen can already take over an empty server, so this gives nobody more than they had.
- **A large site** can be larger than what a proxy in front of Gesso lets through. Raise its limit for `/api/auth/move`, or copy the file to the server and use `gesso restore`, which needs no browser.
- The first screen asks for the setup token that a new server prints, as it does for a new site.
