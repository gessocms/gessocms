+++
title = "What ends when"
description = "Sessions, apps, links and invitations: what each step ends, and what ends by itself."
weight = 51
[extra]
group = "People and access"
+++

This is the one place that says what ends when. The other pages point here.

| What happens | Sessions | AI apps and keys | Preview links they made | Invitations they made | Reset links they made |
| --- | --- | --- | --- | --- | --- |
| Removed under **Settings → People** | end | end | end | end, and so do all others that are open | end, and so do all others that are open |
| Gets a role that may do less | stay, with the new role | stay, with the new role | work while the role may share what they show | end when they were an owner | end when they were an owner |
| In no group of the [identity provider](@/run/identity-provider.md#roles-by-group) any more | end | end | end, because the account becomes a viewer | end when they were an owner | end |
| Signs out | this one ends | stay | stay | stay | stay |
| Signs out one session, the others, or everywhere | those end | they choose | stay | stay | end with the apps and keys |
| Says that a new browser was not them | those of that browser end | end | stay | stay | end |
| Signed out by an owner | end | end | stay | stay | end |
| New password, two-step sign-in, a passkey removed | the others end | they choose | stay | stay | end with the apps and keys |
| Recovery key or reset link | end | end | stay | stay | end |
| An identity provider is [required](@/run/identity-provider.md#require-it) | those without it end | stay | stay | stay | stay |
| Two-step sign-in is [required](@/run/sign-in.md#ask-everybody-for-it) for their role | those made without it stop, and lead to a way to add it | those made without it stop | stay | stay | stay |
| A backup is [restored](@/run/backup.md) | end | end | end | end | end |

Where people choose, disconnecting is what is selected. A link made on the server with `gesso reset-owner` was made by nobody in the team, and ends only by itself, when an owner ends it or when somebody is removed. The [links to a draft](@/write/show-a-draft.md#what-you-can-choose) show drafts and let nobody in. The team sees and withdraws them in the editor.

## What ends by itself

| What | Ends |
| --- | --- |
| Session | 7 days after the sign-in, and after 3 days without use. Owners [change both](@/run/sign-in.md#see-where-you-are-signed-in). |
| Session that began with an identity provider | after 12 hours at the latest, unless you choose [another time](@/run/identity-provider.md#remove-somebody) |
| AI app | after 90 days without use |
| Key for a script | on the day chosen when it was made, or never |
| Preview link | on the day chosen when it was made |
| Invitation | after 72 hours, or once it is used |
| Reset link | after 24 hours (one hour when made on the server), once it is used, when a newer one is made, or when the password changes |
| Mail that waits to be sent | when its person or what it tells about is gone |
