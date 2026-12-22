+++
title = "Auth & team"
description = "Email and password accounts, optional passkeys, recovery keys, sessions, RBAC, and invites."
+++

Gesso uses **email and password** for sign-up and sign-in. The first account to finish setup is the **owner**. Optional WebAuthn passkeys, a single-use recovery key, and session management live under **Menu → Account**. Owners manage teammates from **Team** on the dashboard.

Use `http://localhost:4848` locally. Password login works on that URL. If you later add a passkey, it is bound to `--origin` / `--rp-id`; a key registered for `localhost` will not work on `127.0.0.1`. In production set `--origin` (and `--rp-id` if you use passkeys) before anyone registers.

## Create an account

On first run, enter a display name, email, and a password of at least 15 characters. That owner can invite teammates. Teammates who open an invite link choose their own name, email, and password.

Passwords are stored as salted Argon2id hashes. The process runs at most four hash jobs at once. There is no email-reset flow.

## Sign in

The sign-in screen asks for email (or the account name chosen at registration) and password. **Account → Password and recovery** is where you change or disable a password. Save the recovery key Gesso shows once when you set a password.

Changing a password requires either the current password (when no passkey is registered) or a fresh passkey assertion bound to the current session. You cannot disable the password unless at least one passkey remains.

## Optional passkeys

Passkeys are optional. Add them under **Account → Security** (WebAuthn discoverable credentials: `residentKey` required, `userVerification` required, attestation `none`, ES256). You can register up to ten. Removing a lost key signs out other sessions.

A session cookie alone cannot enroll a passkey. The first passkey on a password account requires the current password (or a fresh assertion). Adding another, or removing a key that is not the last, requires a different registered passkey. Removing the last passkey is allowed only when password sign-in is enabled.

Production `--origin` and `--rp-id` must be set before anyone registers a passkey; changing them later invalidates those credentials.

Failed passkey sign-in always returns the same 401. The server never receives a username on passkey login, so credentials cannot be enumerated that way.

## Single-use recovery keys

A recovery key is 256 random bits. The database stores only its SHA-256 digest. Creating an account, enabling a password, or **Use a recovery key** issues a replacement key and, on recovery, revokes every session in one transaction. Optional passkeys stay registered.

Anyone with the recovery key can reset the password. Treat it like a password.

## Sessions and devices

The session cookie is `__Host-gesso_session`: 256-bit token, SHA-256 stored, `Secure`, `HttpOnly`, `SameSite=Lax`, `Path=/`, no `Domain`, 7-day absolute lifetime (no sliding renewal). HTTPS is required except on localhost.

**Account → Devices** lists sessions with a coarse browser/OS label from the User-Agent at sign-in. Labels are hints, never proof of identity. **Sign out session** revokes one device. **Sign out other sessions** (and `POST /api/auth/logout/others`) keeps the current cookie. Changing or disabling a password, recovering with a key, or removing a passkey also revokes other sessions.

`POST /api/auth/logout` revokes the current session and clears the cookie.

## Roles

| Role | Can |
| --- | --- |
| **Owner** | Everything, including people, site settings, form responses, mail, webhooks, plugins, deploys, backups, the audit log and permanent deletion. |
| **Editor** | Edit content and design, publish, schedule, review, comment, and manage media and collections. |
| **Contributor** | Edit drafts, upload media, comment, and send changes for review. Cannot publish or delete. |
| **Reviewer** | Comment and decide reviews. Cannot edit. |
| **Viewer** | Read the editor, comments, the media library and the dashboard. Can mark their own notifications read. |

[Roles & review](@/governance.md) has the full permission table. The role is read from the database on every request, so a demotion takes effect immediately. You cannot demote or remove the last owner. A request without the needed permission returns **403**.

## Team invites

Owners open **Team**, pick a role, and choose **Create invite link**. Copy the link and share it privately. Each token works once. Default lifetime is 72 hours (API: `ttl_hours` 1–336). Open the link while signed out (`/editor/?invite=<token>`), enter a name, email, and password.

A localhost invite only works on the machine running Gesso. For remote teammates, host the editor at a shared HTTPS origin first.

Owners can list unused invites and revoke them from **Team** (`DELETE /api/auth/invites/{id}`). Changing a role is `PATCH /api/auth/users/{id}` with `{ "role": "editor" }`. Removing a user is `DELETE /api/auth/users/{id}`.

## Lockout

Failed password and passkey attempts use in-memory exponential backoff (cleared on process restart):

| Key | Free attempts | Then | Cap | Forgotten after |
| --- | --- | --- | --- | --- |
| Account + IP | 5 | 1 s, doubling | 15 min | 30 min idle |
| IP | 20 | 1 s, doubling | 15 min | 30 min idle |

Pending WebAuthn challenges expire in two minutes, five per IP, 1000 globally.

The HTTP surface is listed in the [API reference](@/api.md#authentication). Production rules are in [Security](@/security.md).
