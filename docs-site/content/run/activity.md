+++
title = "See who did what"
description = "The activity of the site, with names and times, and for how long it is kept."
weight = 52
[extra]
picture = "The audit log of a site: when, what and who"
caption = "Only owners can read it."
group = "People and access"
+++

1. **Open Settings, then Activity**
   It shows what was changed last. **Audit log** beside it has every sign-in, setting and deletion, too.
2. **Choose Audit log to filter**
   By person, by day or by what happened.

<!-- picture -->

3. **Open an entry for more**

For one page, its [history](@/write/old-version.md) says who changed it.

**Settings → Activity → Audit log** is for owners. It lists sign-ins and failed sign-ins, password and passkey changes, invites and role changes, every change to content, publishing and scheduling, reviews and skipped approvals, settings, webhooks, plugins, deploys, backups, and exports of the site, form responses and the log itself.

Suggested changes and undone edits of page drafts are left out at first; **Show undone edits and AI suggestions** adds them. Filter by category, person, date and text. **Export CSV** writes the filtered rows, up to 50,000. Each entry has the time, the person, what was affected, the client address and a detail. For a setting, a name, an address or a role the detail has the old and the new value: `public address from "https://one.example" to "https://two.example"`. Form, mail and appearance changes name what changed without the values, because some of those are secrets or mail addresses. Behind a proxy, set `GESSO_TRUSTED_PROXY` or every entry shows the address of the proxy.

The editor saves a draft every few seconds. All saves by one person to one page in a sitting are one entry, with the number of saves and the time of the first and the last. A new entry starts after a pause of 30 minutes, from another address, and after anything else that happens to the page, such as a review or a publish.

Entries keep the name of a person or page after it is deleted. Repeated failed sign-ins from one address are one entry too. Apart from entries that still count, Gesso never edits an entry.

**Keep entries** below the list says how long. It is forever at first. With a time from 30 days to 10 years, Gesso deletes older entries once a day, and the change of that time is an entry itself. No route deletes single ones. A person with write access to the database file can, so copy the export elsewhere if you need proof against the server's own administrator.

## If it went wrong

- **Something is missing?** Look at the time it was kept for: older entries are deleted.
- **You see a sign-in that was not you?** Choose a new password, then **Sign out everywhere**.
