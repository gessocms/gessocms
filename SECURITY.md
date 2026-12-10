# Security policy

## Reporting a vulnerability

Please don't open a public issue for a security problem.

Use GitHub's private vulnerability reporting:
[Report a vulnerability](https://github.com/gessocms/gessocms/security/advisories/new).
Only the maintainers can see it.

Include what you found, how to reproduce it, the version or commit, and what an attacker could do. We'll reply within a few days and keep you posted until it's fixed. If you want credit, tell us how you'd like to be named.

## Supported versions

GessoCMS is pre-alpha. Only `main` gets security fixes until the first release.

## How we think about security

- The public site is static HTML, so there's very little to attack there.
- Plugins will run in a WASM sandbox with explicit permissions.
- The editor and API get a strict Content-Security-Policy, CSRF tokens, rate limits, login lockout, an egress allowlist against SSRF, upload validation and an audit log.
- Releases will be signed.
