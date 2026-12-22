# Security policy

## Reporting a vulnerability

Please don't open a public issue for a security problem.

Use GitHub's private vulnerability reporting:
[Report a vulnerability](https://github.com/gessocms/gessocms/security/advisories/new).
Only the maintainers can see it.

Include what you found, how to reproduce it, the version or commit, and what an attacker could do. We'll reply within a few days and keep you posted until it's fixed. If you want credit, tell us how you'd like to be named.

## Supported versions

Security fixes land on `main` and on supported tagged releases.

## How we think about security

- The public site is static HTML, so there's very little to attack there.
- Plugins will run in a WASM sandbox with explicit permissions.
- The editor and API get a strict Content-Security-Policy, CSRF tokens, rate limits, login lockout, an egress allowlist against SSRF, upload validation and an audit log.
- Passwords are hashed with Argon2id. Two-step sign-in and passkeys are built in, and owners can require them.
- Saved passwords, API keys and signing secrets are encrypted. The key is not in backups.
- A site can require a second person to approve every change to the live site.
- Releases come with SHA-256 checksums. Signatures are planned.
