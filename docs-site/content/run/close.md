+++
title = "Close or delete the site"
description = "Stop changes for a while, show visitors a notice, or remove everything."
weight = 58
[extra]
picture = "The two switches that close a site, with a text for visitors"
caption = "One stops changes, the other one stops visitors."
group = "The server"
+++

1. **Open Settings, then Site, and Close the site for a while**

<!-- picture -->

2. **Choose what to close**
   **Nobody can change anything**, or visitors see a notice instead of the site. Write what they read.
3. **Open it again in the same place**

## What the switches do

Under **Settings → Site → Close the site for a while**, an owner can switch two things on, together or each alone:

- **Nobody can change anything.** The site is read-only: the editor, its API and the AI refuse every change and say why. Connected apps go on reading, and hear the reason when they try to suggest, send or publish something. Nothing goes live by itself; what was planned waits, and old suggestions do not expire in that time. Forms on the site take no messages in that time, and say so. Owners can still sign in, make backups and switch it off. An import that is running stops where it is, and goes on when changes are possible again.
- **Visitors see a notice instead of the site.** Every page, and what the search box reads, answers with status 503 and your notice, so search engines come back later and forget nothing. A copy at another host stays online: Gesso cannot close that.

Taking access away works on a read-only site too: owners can remove people, sign them out, withdraw invites and reset links, and disconnect apps, everybody can remove their own AI key, and a preview link can be withdrawn as long as its comments stay. An owner can also [delete everything](#delete-everything), for example after moving to another server. Owners can also [let support in](@/run/support.md#what-they-can-do), who can then look and change nothing.

Everybody in the editor sees that it is on. On the server, `gesso switch` closes the site in the same way, beside this setting: the site is closed while one of the two is on. No owner can undo what was switched on the server, and `gesso switch --read-only off` does not open what an owner has closed. The command says so when that is the case. After it opened a site, work that waited goes on with the next request, or within half a minute.

## Delete everything

1. **Download a [backup](@/run/backup.md) first**, if you could need anything of it.
2. **Open Settings, then Backups, and Delete everything**
3. **Enter the name of the site and your password**
   It cannot be undone.

**Settings → Backups → Delete everything** asks for the name of the site and your password or passkey. It deletes the database, pictures and files, the published site, the key, and every backup and copy in the data directory. Gesso then starts again as on the first day and shows a new setup token once. `gesso erase` does the same while Gesso is stopped, for when nobody can sign in. It also ends what was switched on with `gesso switch`; an owner who deletes everything in the editor does not.

Owners can delete everything also while the site is [closed](#what-the-switches-do), whoever closed it: what is on the server is theirs. If you run servers for others and have to keep something, keep a copy of the data directory. After that, a server that you closed with `gesso switch` takes no new site until you open it.

What is somewhere else stays there: copies at hosts such as Cloudflare or a bucket, backups you downloaded, snapshots of the disk, and files outside the data directory. Delete those there. On an SSD or a copy-on-write disk, deleted files can stay readable to whoever has the disk itself; only an encrypted disk helps against that.

## If it went wrong

- **You cannot open it again?** Whoever runs the server closed it, too. They open it with `gesso switch --read-only off --offline off`.
- **You deleted too much?** Only a backup that is somewhere else brings it back.
