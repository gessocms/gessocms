+++
title = "Sign in with Google, Microsoft or Okta"
description = "Let the team use the accounts it has, with any provider that speaks OpenID Connect."
weight = 49
[extra]
picture = "The form for an identity provider, with the address to enter there"
caption = "Gesso shows the redirect address to copy."
group = "People and access"
+++

1. **Make a web application at the provider**
   Enter the redirect address that Gesso shows.
2. **Open Settings, then People, and Sessions and identity provider**
   Choose **Set up a provider** and enter the issuer, the client ID and the client secret.

<!-- picture -->

3. **Connect your own account**
   That shows whether it works.

| Provider | Issuer | Good to know |
| --- | --- | --- |
| Google Workspace | `https://accounts.google.com` | Enter your domains, because anybody can have a Google account. Google sends no groups, so roles by group do not work. Choose a role for new people instead. |
| Microsoft Entra | `https://login.microsoftonline.com/<tenant ID>/v2.0` | Use the ID of your tenant, not `common`. Leave the domains empty: only people of your tenant get through, and an address may come without word that it was checked. Groups come as object IDs, and only when the app registration has a groups claim. For people in very many groups, send only the groups assigned to the application. |
| Okta | `https://<your org>.okta.com` | Add a groups claim to the ID token, or ask for the scope `groups`. |
| Keycloak | `https://<host>/realms/<realm>` | Add a group mapper. On a private network, start Gesso with `--allow-local-sso`. |

Another installation of Gesso can be the provider too, for an agency and its clients: see [The sites of several clients](@/run/agency.md#one-sign-in).

These notes are a starting point and were not tried with each provider. Their own documentation decides. Gesso's tests run against a stand-in on the same computer.

## If it went wrong

- **Somebody stays out.** The reason is in the [activity](@/run/activity.md) under **Sign-in with the identity provider failed**.
- **The provider is down.** An owner who was chosen for it signs in with **Other ways to sign in**.
- **There is no such owner.** Use [`gesso reset-owner`](@/run/lost-access.md#when-no-owner-can-sign-in) on the server.

## Who gets in

- **An account that is connected.** People connect theirs under **Account**. That takes their current password or a passkey.
- **An invitation or a reset link.** Both can be used with the provider in place of a new password.
- **The same email address**, if you allow it, the first time only. The provider has to have checked the address. It never works for an owner. If the provider does not say whether it checked, a person whose address belongs to an account here stays out until it does, or until they connect that account from the inside. Everybody else comes in as if this were off.
- **New people**, if you allow it, with the role you choose.

**Email domains of your team** narrow the last one down to your own people. A domain counts only when the provider says that it checked the address. If it does not say so, the sign-in page and the audit log give that as the reason. Then invite the person, or leave the domains empty if all accounts at the provider belong to your team.

Without one of these, somebody who comes from the provider stays out. Gesso remembers people by the ID the provider gives them, so a changed or reused address opens no account.

## Roles by group

Give a group a role, and people get it at every sign-in with the provider. Of several groups, the one that may do the most counts: Owner, Editor, then a role of [your own](@/run/roles.md#roles-of-your-own), Contributor, Reviewer, Viewer. Of several roles of your own, the first on the list. For a role that asks where somebody works, choose that for the group. Somebody in the groups of two branches works on both. Once a role came from a group, somebody who is in none of the listed groups any more cannot sign in with the provider. The same happens when you take the last group off the list; the form then says how many people have such a role. When they try, all their sessions end and the account becomes a viewer, so that a password it may still have opens little. Give them a role under **Settings → People**, and they can sign in with the provider again. The role for new people is not for them. A role somebody was given by hand, with an invitation for example, stays when no group gives them another one. The groups never take the last owner away, nor the role of an owner who keeps a password for emergencies.

New people without a listed group stay out, unless you also choose a role for them. When you change which group gives which role, people whose role came from a group sign in again.

The group decides again at every sign-in with the provider, and only then. Somebody who also has a password or a passkey keeps the role until they next use the provider, unless you [require it](@/run/sign-in.md#ask-everybody-for-it). If you change the role of such a person under **Settings → People**, they get the role of their group back the next time, so change the group too.

## Remove somebody

Removing a member under **Settings → People** ends their sessions and deletes the account. What they had planned to go online does not: its page says so at once, and the owners are told. The same happens when somebody gets a role that may not publish, and then they are told themselves. They stay out, also with an identity provider, until an owner invites them or lets them in again. It does not matter whether their group gives a role, whether they disconnected the provider before, or whether you set one up later.

- Gesso recognizes them by the ID they had at a provider and by their email addresses here and there, checked or not. A name for signing in there (`preferred_username`, `upn`) counts too when it looks like an address. So it also keeps out somebody else who gets one of these addresses later, until you let them in.
- It keeps their name, these IDs and these addresses for that, and nothing else. For members it remembers an ID or address they had at a provider before, and deletes it with the account or when they are let in again.
- Open invitations end, because one of them could be theirs. Invite the others again.
- It cannot recognize somebody who comes with another account at the provider and an address it has never seen. If it knows no address of somebody at all, the dialog says so before you remove them. Close their account at the provider as well.

**Sessions and identity provider** under **Settings → People** lists them as **Removed people**. Two people can have had the same address, such as `desk@`. Then both are on the list, each with a line that names the other, and whoever comes with that address stays out until you let both in.

A colleague can have connected their own account with the sign-in of somebody you remove. That account stays open to it. The dialog names the colleague before you remove the member, and the list does afterwards. Once the colleague disconnects it or connects another one, it opens nothing any more.

**Let in again** deletes everything Gesso kept about that person, and about nobody else. So does an invitation they accept with the provider, if Gesso is sure that it is the same person: by the name, or by an ID that was theirs alone. An invitation they accept with a password gives them an account, which they can connect to the provider after you let them in again.

## Require it

With **Require**, passwords and passkeys stop working for everybody except the owners you choose. Those are your way in when the provider is down or its settings are wrong. Gesso only lets you turn it on after an owner signed in with the provider, and only with at least one chosen owner who has a password or a passkey. While it is on, Gesso refuses every step that would take the last such owner away, and you cannot remove the provider or point it somewhere else. If all else fails, `gesso reset-owner` gives an owner a new password that works.

## What the provider does not decide

- Settings you save count for everybody who is not in yet. Somebody who was at the provider at that moment is asked to sign in again. If two owners save at once, the second is told so and nothing is written over.
- Somebody you remove at the provider cannot sign in again, but is not signed out at that moment. Sessions that began with the provider end after 12 hours, and then it is asked again. Choose another time under **Ask the provider again after**, or end the sessions under **Settings → People**. SCIM and sign-out by the provider are not supported.
- Where you require two-step sign-in, the provider has to say that there was a second step (`amr`), or you say in the settings that it asks everybody for one. Without either, people still get in as long as their role needs no second step, and are asked to sign in with the provider again when it does. If you take that setting back, sessions from the provider count as made without a second step, except the one you do it in.
- AI apps and keys have access of their own, and the provider is not asked about them. When somebody leaves, remove them here too, or use **Settings → People → Reset sign-in → Sign out everywhere**.
- Two-step sign-in, passkeys and recovery keys of Gesso are not asked for after a sign-in with the provider.
