+++
title = "Auth & team"
description = "Email and password, optional passkeys, recovery keys, sessions, RBAC, and invites."
+++

Gesso uses **email and password** by default. The first account to finish setup is the **owner**. Optional passkeys, a single-use recovery key, and session management live under **Menu → Account**. Owners manage teammates from **Team** on the dashboard.

Use `http://localhost:4848` locally. If you add a passkey, one registered for `localhost` will not work on `127.0.0.1`. In production set `--origin` and `--rp-id` before anyone registers a passkey; changing them later invalidates existing passkeys. Email and password sign-in is not bound to the relying-party ID.

## Email and password

Registration, invite acceptance, and sign-in use an email address and a password of at least 15 characters. Email is stored uniquely (case-insensitive). The display name can change without affecting sign-in.

On the sign-in screen, enter email and password. Optional: **Sign in with a passkey** if you enrolled one, or **Use a recovery key**.

Passwords are stored as salted Argon2id hashes. The process runs at most four hash jobs at once.

Changing a password from **Account → Password and recovery** requires either the current password (when no passkey is registered) or a fresh passkey assertion bound to the current session. You cannot disable the password unless at least one passkey remains.

## Optional passkeys

Passkeys are WebAuthn discoverable credentials (`residentKey` required, `userVerification` required, attestation `none`, ES256). They are never required to create an account or sign in.

Add one under **Account → Passkeys → Add passkey** (up to ten). The first passkey on a password account is bound to the live session. Adding another, or removing a key that is not the last, requires a different registered passkey. Removing the last passkey is allowed only when password sign-in is enabled. Removing a key signs out other sessions. There is no email reset.

Failed passkey sign-in always returns the same 401. The server never receives a username on passkey login, so credentials cannot be enumerated that way.

## Single-use recovery keys

A recovery key is 256 random bits. The database stores only its SHA-256 digest. Creating an account, enabling a password, or **Use a recovery key** issues a replacement key and, on recovery, revokes every session in one transaction. Registered passkeys stay in place.

Anyone with the recovery key can reset the password. Treat it like a password. Gesso has no email reset flow.

## Sessions and devices

The session cookie is `__Host-gesso_session`: 256-bit token, SHA-256 stored, `Secure`, `HttpOnly`, `SameSite=Lax`, `Path=/`, no `Domain`, 7-day absolute lifetime (no sliding renewal). HTTPS is required except on localhost.

**Account → Devices** lists sessions with a coarse browser/OS label from the User-Agent at sign-in. Labels are hints, never proof of identity. **Sign out session** revokes one device. **Sign out other sessions** (and `POST /api/auth/logout/others`) keeps the current cookie. Changing or disabling a password, recovering with a key, or removing a passkey also revokes other sessions.

`POST /api/auth/logout` revokes the current session and clears the cookie.

## Roles

| Role | Can |
| --- | --- |
| **Owner** | Everything editors can, plus users, invites, renaming the site, reading form submissions, enabling or disabling traffic measurement, outbound webhooks, and installing or configuring extensions. |
| **Editor** | Edit content and design, publish, schedule, comment, and manage media. Cannot change other users, webhooks, or extension install/config. |
| **Viewer** | Read the editor, comments, media library, and public-looking dashboards. Cannot write. Can mark their own notifications read. |

The role is read from the database on every request, so a demotion takes effect immediately. You cannot demote or remove the last owner. Webhook management and extension install, enable, disable, and config return **403** for editor and viewer.

## Team invites

Owners open **Team**, pick **Viewer** or **Editor**, and choose **Create invite link**. Copy the link and share it privately. Each token works once. Default lifetime is 72 hours (API: `ttl_hours` 1–336). Open the link while signed out (`/editor/?invite=<token>`), enter a name, email, and password, then create the account.

A localhost invite only works on the machine running Gesso. For remote teammates, host the editor at a shared HTTPS origin first.

Owners can list unused invites and revoke them from **Team** (`DELETE /api/auth/invites/{id}`). Changing a role is `PATCH /api/auth/users/{id}` with `{ "role": "editor" }`. Removing a user is `DELETE /api/auth/users/{id}`.

## Lockout

Failed passkey and password attempts use in-memory exponential backoff (cleared on process restart):

| Key | Free attempts | Then | Cap | Forgotten after |
| --- | --- | --- | --- | --- |
| Account + IP | 5 | 1 s, doubling | 15 min | 30 min idle |
| IP | 20 | 1 s, doubling | 15 min | 30 min idle |

Pending WebAuthn challenges expire in two minutes, five per IP, 1000 globally.

The HTTP surface is listed in the [API reference](@/api.md#authentication). Production rules are in [Security](@/security.md).
