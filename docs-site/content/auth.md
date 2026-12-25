+++
title = "Auth & team"
description = "Email and password accounts, two-step sign-in, passkeys, account recovery, sessions, RBAC, and invites."
+++

Gesso uses **email and password** for sign-up and sign-in. The first account to finish setup is the **owner**. Two-step sign-in, WebAuthn passkeys, a single-use recovery key, and session management live under **Account**, behind your name in the menu. Owners manage teammates from **Settings → People**.

Use `http://localhost:4848` locally. Password login works on that URL. If you later add a passkey, it is bound to `--origin` / `--rp-id`; a key registered for `localhost` will not work on `127.0.0.1`. In production set `--origin` (and `--rp-id` if you use passkeys) before anyone registers.

## Create an account

On first run, Gesso prints its address and a setup token in the terminal. A browser on the same computer does not need the token. From any other computer, or through a proxy or tunnel, setup asks for it. Set `GESSO_SETUP_TOKEN` to choose your own; setup then always asks.

Enter a display name, email, and a password of at least 15 characters. That owner can invite teammates. Teammates who open an invite link choose their own name, email, and password.

Passwords are stored as salted Argon2id hashes. The process runs at most four hash jobs at once, and two for one address or browser. See [Lost access](#lost-access) for the ways back in.

## Sign in

The sign-in screen asks for email (or the account name chosen at registration) and password. **Account → Password and recovery** is where you change or disable a password. Save the recovery key Gesso shows once when you set a password.

Changing a password requires either the current password (when no passkey is registered) or a fresh passkey assertion bound to the current session. You cannot disable the password unless at least one passkey remains.

## Two-step sign-in

With two-step sign-in, a password alone is not enough: you also enter a code from an authenticator app on your phone. Any app that supports TOTP works (6 digits, 30 seconds, SHA-1).

1. Open **Account → Two-step sign-in** and enter your password.
2. Scan the QR code, or type the key into the app.
3. Enter the code the app shows.
4. Save the ten recovery codes. Each one signs you in once if you lose the phone. **Get new recovery codes** replaces them.

Turning it on signs out your other devices. Turning it off, or getting new codes, needs your password and a code. Each code works once, and wrong codes count toward the [lockout](#lockout).

The key shared with your phone is stored encrypted, like every [saved secret](@/security.md#secrets-at-rest). Recovery codes are stored as SHA-256 only. A passkey already combines your device with your fingerprint, face or PIN, so signing in with one never asks for a code.

### Require it

Owners choose under **Settings → People → Require two-step sign-in** which roles must use it. People with those roles need a passkey, a password and a code, or an identity provider that confirms a second step. What counts is how somebody signed in, not what their account could do: a session that began without a second step stops the moment the rule or a new role asks for one, and so do the AI apps and keys made in it. The person then sees what helps them: set up an authenticator app, sign in again with the passkey they have, or sign in with the provider again. Who has none of these needs a [reset link](#lost-access). Protect your own account before you require it for owners.

## Optional passkeys

Passkeys are optional. Add them under **Account → Security** (WebAuthn discoverable credentials: `residentKey` required, `userVerification` required, attestation `none`, ES256 or RS256). You can register up to ten. Removing a lost key signs out other sessions.

A session cookie alone cannot enroll a passkey. The first passkey on a password account requires the current password (or a fresh assertion). Adding another, or removing a key that is not the last, requires a different registered passkey. Removing the last passkey is allowed only when password sign-in is enabled.

Production `--origin` and `--rp-id` must be set before anyone registers a passkey; changing them later invalidates those credentials.

Failed passkey sign-in always returns the same 401. The server never receives a username on passkey login, so credentials cannot be enumerated that way.

## Single-use recovery keys

A recovery key is 256 random bits. The database stores only its SHA-256 digest. Creating an account, enabling a password, or **Use a recovery key** issues a replacement key and, on recovery, revokes every session in one transaction. Optional passkeys stay registered.

Anyone with the recovery key can reset the password. Treat it like a password. It does not turn off two-step sign-in.

## Lost access

| You lost | Way back |
| --- | --- |
| Your password | **Forgot your password?** on the sign-in page, where the site can send mail. **Use a recovery key** always works. |
| Your password and the recovery key | Ask an owner for a reset link. |
| Your phone | A recovery code in place of the app code. |
| Your phone and the recovery codes | Ask an owner for a reset link that also turns off two-step sign-in. |
| Every owner is locked out | `gesso reset-owner` on the server. |

**By mail.** Once the site [can send mail](@/governance.md#email), the sign-in page offers **Forgot your password?**. The link in the mail works once, for one hour. The answer on the page is the same for every address, so it tells nobody who has an account here, and it takes the same time. One account gets at most one such mail a minute, and five an hour. The new password signs out every browser, a second mail says that it was changed, and two-step sign-in stays on. Where people have to sign in with an identity provider, the mail says that instead of sending a link. An account that has a passkey and no password gets no link either: the mail says to use the passkey, or to ask an owner for a link. Whoever can read somebody's mail can choose their password this way, so use two-step sign-in for owners, or switch it off under **Settings → People → Sessions and identity provider → Forgotten passwords**. Recovery keys and `gesso reset-owner` do not depend on it.

**Reset links.** An owner opens **Settings → People**, chooses **Reset sign-in** next to a member, and shares the link privately. It works once, for 24 hours. Nothing changes until it is used. Then the member chooses a new password, gets a new recovery key, and is signed out everywhere. A newer link replaces an older one, and a link stops working when the member changes the password in the meantime. While it is open, **People** shows it beside the member, with who made it, and every owner can end it with **End link**. It also ends [with the access of the owner who made it](#what-ends).

When an [identity provider](#sign-in-with-an-identity-provider) is set up, the link can also connect it to the account. The old password stops working then. An owner who has to keep a password as a way in chooses a new one instead.

**On the server.** Whoever can read the data directory can make a link for an owner, also while Gesso runs:

```sh
gesso reset-owner --data-dir ./data
gesso reset-owner --data-dir ./data --user ada@example.com   # when there are several owners
gesso reset-owner --data-dir ./data --remove-two-factor      # the phone is gone too
docker compose exec gesso /gesso reset-owner                 # in the container
```

It prints a link that works once, for one hour. While an identity provider is required, this owner can also sign in without it from then on, even if nobody uses the link. The command says so, and it is in the audit log. Change it under **Settings → People** when it is not needed any more. Making a link, using it, and every change to two-step sign-in is in the audit log.

## Sessions and devices

The session cookie is `__Host-gesso_session`: 256-bit token, SHA-256 stored, `Secure`, `HttpOnly`, `SameSite=Lax`, `Path=/`, no `Domain`, HTTPS is required except on localhost.

A session ends 7 days after the sign-in, and earlier when nobody used it for 3 days. Owners change both under **Settings → People → Sessions and identity provider**: 15 minutes to 90 days without use, one hour to 90 days in all. A shorter time also ends sessions that are open now. Use is what a person does in the editor: typing, clicking, moving the pointer, scrolling, also in the canvas and in previews. What a tab saves or asks for by itself does not count. Scrolling inside a PDF counts from the click into it, and again when the pointer leaves it.

**Account → Devices** lists sessions with their last use, how you signed in, and a coarse browser/OS label from the User-Agent at sign-in. Labels are hints, never proof of identity. **Sign out session** revokes one device. **Sign out other sessions** (and `POST /api/auth/logout/others`) keeps the current cookie. Changing or disabling a password, recovering with a key, or removing a passkey also revokes other sessions. [AI apps and keys](@/ai-apps.md#disconnect) are not sessions: the same screens offer to disconnect them, and recovering with a key always does.

**Sign out everywhere** ends all of them, this one included. An owner can do it for a member under **Settings → People → Reset sign-in**, which also disconnects that person's AI apps and keys and ends reset links they made. It does not change how they sign in.

`POST /api/auth/logout` revokes the current session and clears the cookie.

### A new browser

When your account is used in a browser it was not used in before, your other sessions ask whether it was you, and you get an email if [email](@/governance.md#email) is set up. **No, sign it out** ends every session of that browser and disconnects your AI apps and keys, because whoever it was could have made one. Then choose a new password. Browsers are told apart by a random cookie, `__Host-gesso_browser`, that is stored as a hash and signs nobody in. Clearing cookies makes a browser new.

### What ends

This is the one place that says what ends when. The other pages point here.

| What happens | Sessions | AI apps and keys | Preview links they made | Invitations they made | Reset links they made |
| --- | --- | --- | --- | --- | --- |
| Removed under **Settings → People** | end | end | end | end, and so do all others that are open | end, and so do all others that are open |
| Gets a role that may do less | stay, with the new role | stay, with the new role | work while the role may share what they show | end when they were an owner | end when they were an owner |
| In no group of the [identity provider](#roles-by-group) any more | end | end | end, because the account becomes a viewer | end when they were an owner | end |
| Signs out | this one ends | stay | stay | stay | stay |
| Signs out one session, the others, or everywhere | those end | they choose | stay | stay | end with the apps and keys |
| Says that a new browser was not them | those of that browser end | end | stay | stay | end |
| Signed out by an owner | end | end | stay | stay | end |
| New password, two-step sign-in, a passkey removed | the others end | they choose | stay | stay | end with the apps and keys |
| Recovery key or reset link | end | end | stay | stay | end |
| An identity provider is [required](#require-it-1) | those without it end | stay | stay | stay | stay |
| Two-step sign-in is [required](#require-it) for their role | those made without it stop, and lead to a way to add it | those made without it stop | stay | stay | stay |
| A backup is [restored](@/operations.md) | end | end | end | end | end |

Where people choose, disconnecting is what is selected. A link made on the server with `gesso reset-owner` was made by nobody in the team, and ends only by itself, when an owner ends it or when somebody is removed. [Preview links](@/editor.md#share-a-draft) show drafts and let nobody in. The team sees and withdraws them in the editor.

Without anybody doing anything:

| What | Ends |
| --- | --- |
| Session | 7 days after the sign-in, and after 3 days without use. Owners [change both](#sessions-and-devices). |
| Session that began with an identity provider | after 12 hours at the latest, unless you choose [another time](#remove-somebody) |
| AI app | after 90 days without use |
| Key for a script | on the day chosen when it was made, or never |
| Preview link | on the day chosen when it was made |
| Invitation | after 72 hours, or once it is used |
| Reset link | after 24 hours (one hour when made on the server), once it is used, when a newer one is made, or when the password changes |
| Mail that waits to be sent | when its person or what it tells about is gone |

## Sign in with an identity provider

Your team can sign in with Google Workspace, Microsoft Entra, Okta, Keycloak or another OpenID Connect provider. Gesso uses the authorization code flow with PKCE. It needs a provider that signs ID tokens with RS256, PS256, ES256 (or their longer variants) or EdDSA, and that Gesso can reach over HTTPS.

1. At the provider, create a **web application**. As the redirect address enter the one Gesso shows, `https://cms.example.com/api/auth/sso/callback`.
2. In Gesso open **Settings → People → Sessions and identity provider → Set up a provider**. Enter a name for the button, the issuer, the client ID and the client secret. Saving reads the description of the provider and says what is wrong with it.
3. Connect your own account. That shows that the settings work.

| Provider | Issuer | Good to know |
| --- | --- | --- |
| Google Workspace | `https://accounts.google.com` | Enter your domains, because anybody can have a Google account. Google sends no groups, so roles by group do not work. Choose a role for new people instead. |
| Microsoft Entra | `https://login.microsoftonline.com/<tenant ID>/v2.0` | Use the ID of your tenant, not `common`. Leave the domains empty: only people of your tenant get through, and an address may come without word that it was checked. Groups come as object IDs, and only when the app registration has a groups claim. For people in very many groups, send only the groups assigned to the application. |
| Okta | `https://<your org>.okta.com` | Add a groups claim to the ID token, or ask for the scope `groups`. |
| Keycloak | `https://<host>/realms/<realm>` | Add a group mapper. On a private network, start Gesso with `--allow-local-sso`. |

These notes are a starting point and were not tried with each provider. Their own documentation decides. Gesso's tests run against a stand-in on the same computer.

### Who gets in

- **An account that is connected.** People connect theirs under **Account**. That takes their current password or a passkey.
- **An invitation or a reset link.** Both can be used with the provider in place of a new password.
- **The same email address**, if you allow it, the first time only. The provider has to have checked the address. It never works for an owner. If the provider does not say whether it checked, a person whose address belongs to an account here stays out until it does, or until they connect that account from the inside. Everybody else comes in as if this were off.
- **New people**, if you allow it, with the role you choose.

**Email domains of your team** narrow the last one down to your own people. A domain counts only when the provider says that it checked the address. If it does not say so, the sign-in page and the audit log give that as the reason. Then invite the person, or leave the domains empty if all accounts at the provider belong to your team.

Without one of these, somebody who comes from the provider stays out. Gesso remembers people by the ID the provider gives them, so a changed or reused address opens no account.

### Roles by group

Give a group a role, and people get it at every sign-in with the provider. Of several groups, the one that may do the most counts: Owner, Editor, then a role of [your own](@/governance.md#roles-of-your-own), Contributor, Reviewer, Viewer. Of several roles of your own, the first on the list. For a role that asks where somebody works, choose that for the group. Somebody in the groups of two branches works on both. Once a role came from a group, somebody who is in none of the listed groups any more cannot sign in with the provider. The same happens when you take the last group off the list; the form then says how many people have such a role. When they try, all their sessions end and the account becomes a viewer, so that a password it may still have opens little. Give them a role under **Settings → People**, and they can sign in with the provider again. The role for new people is not for them. A role somebody was given by hand, with an invitation for example, stays when no group gives them another one. The groups never take the last owner away, nor the role of an owner who keeps a password for emergencies.

New people without a listed group stay out, unless you also choose a role for them. When you change which group gives which role, people whose role came from a group sign in again.

The group decides again at every sign-in with the provider, and only then. Somebody who also has a password or a passkey keeps the role until they next use the provider, unless you [require it](#require-it). If you change the role of such a person under **Settings → People**, they get the role of their group back the next time, so change the group too.

### Remove somebody

Removing a member under **Settings → People** ends their sessions and deletes the account. What they had planned to go online does not: its page says so at once, and the owners are told. The same happens when somebody gets a role that may not publish, and then they are told themselves. They stay out, also with an identity provider, until an owner invites them or lets them in again. It does not matter whether their group gives a role, whether they disconnected the provider before, or whether you set one up later.

- Gesso recognizes them by the ID they had at a provider and by their email addresses here and there, checked or not. A name for signing in there (`preferred_username`, `upn`) counts too when it looks like an address. So it also keeps out somebody else who gets one of these addresses later, until you let them in.
- It keeps their name, these IDs and these addresses for that, and nothing else. For members it remembers an ID or address they had at a provider before, and deletes it with the account or when they are let in again.
- Open invitations end, because one of them could be theirs. Invite the others again.
- It cannot recognize somebody who comes with another account at the provider and an address it has never seen. If it knows no address of somebody at all, the dialog says so before you remove them. Close their account at the provider as well.

**Sessions and identity provider** under **Settings → People** lists them as **Removed people**. Two people can have had the same address, such as `desk@`. Then both are on the list, each with a line that names the other, and whoever comes with that address stays out until you let both in.

A colleague can have connected their own account with the sign-in of somebody you remove. That account stays open to it. The dialog names the colleague before you remove the member, and the list does afterwards. Once the colleague disconnects it or connects another one, it opens nothing any more.

**Let in again** deletes everything Gesso kept about that person, and about nobody else. So does an invitation they accept with the provider, if Gesso is sure that it is the same person: by the name, or by an ID that was theirs alone. An invitation they accept with a password gives them an account, which they can connect to the provider after you let them in again.

### Require it

With **Require**, passwords and passkeys stop working for everybody except the owners you choose. Those are your way in when the provider is down or its settings are wrong. Gesso only lets you turn it on after an owner signed in with the provider, and only with at least one chosen owner who has a password or a passkey. While it is on, Gesso refuses every step that would take the last such owner away, and you cannot remove the provider or point it somewhere else. If all else fails, `gesso reset-owner` gives an owner a new password that works.

### What the provider does not decide

- Settings you save count for everybody who is not in yet. Somebody who was at the provider at that moment is asked to sign in again. If two owners save at once, the second is told so and nothing is written over.
- Somebody you remove at the provider cannot sign in again, but is not signed out at that moment. Sessions that began with the provider end after 12 hours, and then it is asked again. Choose another time under **Ask the provider again after**, or end the sessions under **Settings → People**. SCIM and sign-out by the provider are not supported.
- Where you require two-step sign-in, the provider has to say that there was a second step (`amr`), or you say in the settings that it asks everybody for one. Without either, people still get in as long as their role needs no second step, and are asked to sign in with the provider again when it does. If you take that setting back, sessions from the provider count as made without a second step, except the one you do it in.
- AI apps and keys have access of their own, and the provider is not asked about them. When somebody leaves, remove them here too, or use **Settings → People → Reset sign-in → Sign out everywhere**.
- Two-step sign-in, passkeys and recovery keys of Gesso are not asked for after a sign-in with the provider.

## Roles

| Role | Can |
| --- | --- |
| **Owner** | Everything, including people, site settings, form responses, mail, webhooks, plugins, deploys, backups, the audit log and permanent deletion. |
| **Editor** | Edit content and design, publish, schedule, review, comment, and manage media and content types. |
| **Contributor** | Edit drafts, upload media, comment, and send changes for review. Cannot publish or delete. |
| **Reviewer** | Comment and decide reviews. Cannot edit. |
| **Viewer** | Read the editor, comments, the media library and **Home**. Can mark their own notifications read. |

Owners can also make [roles of their own](@/governance.md#roles-of-your-own), for the whole site or a part of it.

[Roles & review](@/governance.md) has the full permission table. The role is read from the database on every request, so a demotion takes effect immediately. You cannot demote or remove the last owner. A request without the needed permission returns **403**.

## Team invites

Owners open **Settings → People**, pick a role, and choose **Create invite link**. Copy the link and share it privately. The page behind it says who invites to which site and in which role. Each token works once. Default lifetime is 72 hours (API: `ttl_hours` 1–336). Open the link while signed out (`/editor/?invite=<token>`), enter a name, email, and password.

A localhost invite only works on the machine running Gesso. For remote teammates, host the editor at a shared HTTPS origin first.

Owners can list unused invites and revoke them from **Settings → People** (`DELETE /api/auth/invites/{id}`). Changing a role is `PATCH /api/auth/users/{id}` with `{ "role": "editor" }`. Removing a user is `DELETE /api/auth/users/{id}`.

## Access for support

Somebody who helps you does not need an account. Under **Settings → People → Access for support**, an owner enters the name of the person, what they come for, whether they may only look or also change and publish pages, and a time between one hour and seven days. Gesso shows a link once. It works one time, and only until the time is over.

- The person is not a member. They have no password and no passkey, cannot make one, cannot connect an app, and cannot use the AI, which needs a key of their own. With the right to change pages, they see what apps have suggested and can keep or discard it. Somebody who may only look does not see suggestions.
- They never see settings, people, backups, saved passwords or the audit log. What needs an owner, you do yourself.
- Every page and list they look at and everything they change is in the audit log with their name. **What they did** shows it beside the visit.
- **End now** signs them out at once. So does the end of the time, and the removal of the owner who made the link. Their preview links end then too. What they had planned does not go live: the page and the calendar stop naming a time, and the owners are told.
- All of this works while [nobody can change anything](@/publish.md#close-the-site-for-a-while). Then the person can only look.

All owners get a mail when somebody is let in, if the site sends mail.

## Lockout

Failed password, passkey and code attempts use in-memory exponential backoff (cleared on process restart):

| Key | Free attempts | Then | Cap | Forgotten after |
| --- | --- | --- | --- | --- |
| Account + caller | 5 | 1 s, doubling | 15 min | 30 min idle |
| Caller | 20 | 1 s, doubling | 15 min | 30 min idle |

A caller is an IP address, or a browser in which this account signed in before (see [a new browser](#a-new-browser)). So strangers behind the same address cannot lock you out of the browser you use. The limits are the same for both. Wrong codes of two-step sign-in count for the account from all addresses together, and separately for each of its own browsers.

Whoever opens a valid invitation or reset link, or signs in with a passkey, does not wait for the lock of their address.

Pending WebAuthn challenges expire in two minutes, five per caller, 1000 globally. A sign-in at an identity provider has ten minutes, ten per caller. When there are too many, those of unknown callers go first. The lock for passwords has no part in it, because there is nothing to guess: only codes the provider refuses count, up to a pause of one minute. An answer nobody asked for is turned away without being counted.

Failed attempts are in the audit log. Repeated ones from one address are one entry with their number, and after 200 entries the rest is one entry for all.

The HTTP surface is listed in the [API reference](@/api.md#authentication). Production rules are in [Security](@/security.md).
