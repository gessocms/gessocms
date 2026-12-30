# Releases

This file says how a release is made and what the version numbers mean. There is
no Homebrew tap yet.

## Version numbers

Gesso uses [semantic versioning](https://semver.org) for these things, and only
for these: the command line and `GESSO_*` settings, the public REST and GraphQL
API, webhook payloads, and the data folder.

| Number | Before 1.0 | From 1.0 on |
| --- | --- | --- |
| Patch, 0.3.**1** | Fixes only. Nothing new, and none of the four above changes on purpose. The changelog names every fix. | the same |
| Minor, 0.**4**.0 | New things. May change one of the four above, and says so under "Before you update". | New things. Changes nothing that worked. |
| Major | | May change one of the four above. |

- **Updating** always works from any older version, in one step. The database is
  moved forward on the first start.
- **Going back**: an older version does not open a database that a newer one has
  changed. Gesso keeps a copy from before each change, and `gesso restore` puts
  it back. What was written since then is lost.
- **Security fixes** come for the newest minor version. Before 1.0 there is no
  second supported line.
- **Pre-releases** are named `v0.4.0-rc.1`. `install.sh` and the image tag
  `latest` never pick them.
- The HTML of published pages and the API under `/api/editor` can change in any
  version. The editor is their only user.

## What a release consists of

| File | What it is |
| --- | --- |
| `gesso-<target>` | The program, for Linux and macOS on x86_64 and aarch64, and Windows on x86_64 |
| `SHA256SUMS` | Checksums of the programs, `gesso.cdx.json` and `gesso.rb` |
| `SHA256SUMS.sigstore.json` | Signature of the checksums, made by the release workflow |
| `gesso.cdx.json` | The crates and npm packages that are inside the program (CycloneDX 1.6). The standard library of Rust and the C library musl are not listed |
| `gesso.rb` | The Homebrew formula for this version |
| `ghcr.io/gessocms/gessocms:<tag>` | The image, for linux/amd64 and linux/arm64, signed |

There is no signing key that could be lost or stolen. The workflow proves to
[Sigstore](https://www.sigstore.dev) that it is this workflow in this repository
at this tag, and the signature says so. Each signature is written into
a public log, with the name of the repository and the tag. GitHub keeps
attestations of where each file was built and what is in it.

## Check a download by hand

```sh
sha256sum --check --ignore-missing SHA256SUMS

cosign verify-blob \
  --bundle SHA256SUMS.sigstore.json \
  --certificate-identity "https://github.com/gessocms/gessocms/.github/workflows/release.yml@refs/tags/v0.1.0" \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com \
  SHA256SUMS

gh attestation verify gesso-x86_64-unknown-linux-musl --repo gessocms/gessocms
gh attestation verify oci://ghcr.io/gessocms/gessocms:v0.1.0 --repo gessocms/gessocms
```

macOS and Windows show a warning for programs that were not signed with a
certificate from Apple or Microsoft. Gesso has neither. `install.sh` and
Homebrew are not affected, because the warning is for files from a browser.

## Build it again and compare

`.github/scripts/build-release.sh <target>` is what the workflow runs. It keeps the time and
the folder of the build out of the program. With the same commit, the
Rust version in `rust-toolchain.toml`, the same `editor/dist` and the same
system and C compiler, the result should have the same checksum. The system and
the C compiler have no fixed version: [SECURITY.md](../SECURITY.md) names what
has none.

What was tried is under "Reproducible builds" at the end. A comparison between two
computers, and one with a file from the workflow, has not been made.

## Make a release

Tags, releases and images are published by the maintainer only.

1. Run the **release** workflow by hand from `main`. It builds, starts and
   checks everything, and publishes nothing. Its files can be downloaded. Run
   **perf** by hand as well: only there a site with 20,000 posts is measured.
2. In a pull request: set `version` in `Cargo.toml`, run `cargo build` so that
   `Cargo.lock` follows, and rename "Unreleased" in `CHANGELOG.md` to the
   version and date, with a new empty "Unreleased" above it. The release fails
   without such a section.
   In the same pull request, give the version a few rows under `versions` in
   `website/src/words/pages/changelog.mjs`, and take out of
   [ROADMAP.md](ROADMAP.md) and `website/src/words/pages/roadmap.mjs` what is done. The website
   takes the number and the day from `CHANGELOG.md` when it is built, so
   deploy it when the release is out, not before.
   Does it close a security hole? Then it needs a part `### Security`, with exactly
   that name. The daily check of Gesso and people with a feed reader find the fix
   by it: `https://github.com/gessocms/gessocms/releases.atom`. The check does not
   show pre-releases. Its address comes from `repository` in `Cargo.toml`.
3. `bash .github/scripts/check-release.sh`
4. After the merge, tag that commit: `git tag -a v0.1.0 -m "Gesso 0.1.0" && git push origin v0.1.0`.
   With a key for signing, `-s` in place of `-a`. A commit that is not on `main` is refused.
5. When the files are built, look at them in the summary of the run, then
   approve the environment `release`. Two jobs wait for it: one signs and
   publishes the files, the other one the image.
6. When the workflow is done, run `install.sh` with `GESSO_REQUIRE_SIGNATURE=1`
   on a computer that has cosign, and pull the image.
7. Copy `gesso.rb` into `Formula/` of the tap (below), after a check with
   `sha256sum --check --ignore-missing SHA256SUMS` and with cosign as above.

If one target fails, the release is published without it, and without the
formula. "Re-run failed jobs" builds it and adds it later; the checksums are
signed again.

**What is published never changes.** The workflow stops before it signs when a
file or an image would replace another one. So a tag that was moved needs a new
version. If a run ended in the middle of an upload, it can also stop and ask
you to look: delete a release that nobody has used yet, and run the job again.
`latest` does not go back when the run of an older version is repeated.

### Once, before the first release

- `main` is protected by the ruleset `main` (Settings, Rules): changes come through
  a pull request whose checks have passed, and nobody can delete the branch or
  replace its history. The rules name each check, such as `e2e (1 of 4)`. If a
  job in `.github/workflows/` gets another name, change it there too, or
  every pull request waits for a check that no longer runs. The check on macOS is not
  among them, because GitHub often has no machine free. Look at it yourself.
- Protect tags that match `v*` (Settings, Rules), so that only the maintainer
  can make, move or delete them. This is what everything else rests on: a run
  uses the workflow file of the tagged commit, so whoever can tag any commit can
  also leave out its checks.
- Make the environment `release` (Settings, Environments) with the maintainer as
  required reviewer, and allow only tags that match `v*`. **Without this GitHub
  makes an environment that approves everything by itself.**
- After the first image, make the package public in the settings of GHCR.
- Create the repository `gessocms/homebrew-tap` with a folder `Formula`. People
  then install with `brew install gessocms/tap/gesso`. The workflow does
  not write to it: that would need a stored token with rights to another
  repository.
- Create the labels `deploy` and `good first issue`, which the issue forms and
  [GOOD_FIRST_ISSUES.md](GOOD_FIRST_ISSUES.md) use, and open those issues.
- Have [LICENSE_FAQ.md](LICENSE_FAQ.md) read by a lawyer.
- Try what was only tried with stand-ins on one computer: signing in with a real
  Google, Entra, Okta and Keycloak (the notes in `docs-site/content/run/identity-provider.md` are
  not checked against them), connecting Claude, ChatGPT and Claude Code over
  HTTPS to a public address, and a mail through a real server.
- Decide where the public demo runs and have somebody from outside attack it
  before it is linked anywhere. [DEMO.md](DEMO.md) says how it works, what was
  measured, what a tester should get, what hosting costs, and the steps. A
  release does not update a demo: put the new program there and start it again.
- Try the deploy files and note it in [deploy/README.md](../deploy/README.md).
- Turn on in `website/data/site.json` what exists by then (the installer, the
  demo, what was tried with real AI apps and a real move), take the pictures
  again and look at the page. [website/README.md](../website/README.md) says how.
- Check that these addresses answer, because the website names them:
  `gessocms.com/install.sh` (comes with the website), `docs.gessocms.com` with
  `/run/install/`, `/run/import/`, `/write/claude/`, `/write/ai-help/`,
  `/run/locations/` and `/build/content-api/`, and on GitHub
  `main` with `bench/`, `SECURITY.md` and `LICENSE`. The public demo has no
  address yet.
- Upload `assets/brand/avatar-light.png` or `avatar-dark.png` as the picture of
  the accounts, and `assets/brand/og.png` as the social preview of the
  repository.

## Reproducible builds

| Tried | Result |
| --- | --- |
| Two folders on one Mac (Apple silicon), 23 December 2026 | The same file, bit for bit |
| Linux, Windows, two computers, the image | Not tried |
