# Security policy

## Reporting a vulnerability

Please don't open a public issue for a security problem.

Use GitHub's private vulnerability reporting:
[Report a vulnerability](https://github.com/gessocms/gessocms/security/advisories/new).
Only the maintainers can see it.

Include what you found, how to reproduce it, the version or commit, and what an attacker could do. We'll reply within a few days and keep you posted until it's fixed. If you want credit, tell us how you'd like to be named.

## Supported versions

Security fixes land on `main` and in a new patch release of the newest minor version. Before 1.0 there is no second supported line. See [docs/RELEASING.md](docs/RELEASING.md).

## How we think about security

- The public site is finished files. If only those are served, from [a host](https://docs.gessocms.com/run/hosts/) or by a web server from the [published folder](https://docs.gessocms.com/run/proxy/#serve-the-finished-folder), there is very little to attack there. In the [deployment that we recommend](https://docs.gessocms.com/run/internet/), the same Gesso that gives out the files also has the editor, the forms and the API. The web server in front answers for the editor at its own name only.
- The program of an add-on runs in a WASM sandbox, and does only what an owner allowed it.
- The editor and API get a strict Content-Security-Policy, CSRF tokens, rate limits, login lockout, an egress allowlist against SSRF, upload validation and an audit log.
- Passwords are hashed with Argon2id. Two-step sign-in and passkeys are built in, and owners can require them.
- Saved passwords, API keys and signing secrets are encrypted. The key is not in backups.
- A site can require a second person to approve every change to the live site.
- Actions, base images and packages from npm and crates.io have fixed versions. Not fixed are the musl C compiler and library, which come from the packages of Debian and Ubuntu, the build systems of GitHub (`ubuntu-24.04`, `macos-15`, `windows-2025`) with the compilers in them, and BuildKit, which builds the image. The files of a release come with SHA-256 checksums, a signature, attestations of where they were built, and a list of what is inside. [How to check them](docs/RELEASING.md#check-a-download-by-hand). There is no release yet.
