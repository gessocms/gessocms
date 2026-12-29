# Good first issues

Small tasks that need no deep knowledge of the code and that somebody can finish
in a day. Each has a clear end. This list is the draft for issues: none has been
opened yet. When one is, put its number here, and take the line out when it is
done.

Say in the issue that you are on it. [CONTRIBUTING.md](../CONTRIBUTING.md) has the
setup.

## Without writing Rust or TypeScript

1. **Try a deploy file.** Deploy Gesso to Railway, Render, Fly, Coolify or
   CasaOS with the files in [deploy/](../deploy/README.md), and report with the
   issue form "I tried a deploy file".
   *Done when:* the table there has a date instead of "Nobody yet", and the
   files contain what you had to change.
2. **Try the systemd unit.** `deploy/gesso.service` was written on a Mac and
   nobody has started it yet. Follow
   [On a Linux server without Docker](https://docs.gessocms.com/run/install/#on-a-linux-server-without-docker).
   *Done when:* `systemd-analyze verify` is quiet, you can sign in, upload a
   picture and publish, and the table in `deploy/README.md` names the system, the
   date and what you had to change.
3. **An example for Traefik**, next to the ones for Caddy and nginx, with the
   right value for `GESSO_TRUSTED_PROXY`.
   *Done when:* you can sign in through it, and the log has no line that says
   `X-Forwarded-For` is ignored.
4. **Packages for Windows.** A Scoop manifest or a winget package that takes the
   checksum from `SHA256SUMS`, made by a script like
   `.github/scripts/homebrew-formula.sh`.
   *Needs:* a release. *Done when:* `check-release.sh` tries the script.
5. **Build a release again and compare.** Follow "Build it again and compare" in
   [RELEASING.md](RELEASING.md) on Linux, with the checksum of a release.
   *Needs:* a release. *Done when:* the file says what you got, also if the two
   are different.
6. **Run the benchmarks.** [bench/](../bench/README.md) is written so that a
   stranger can repeat it. Be that stranger, and correct what was unclear. Most
   welcome from people who know WordPress, Ghost, Strapi, Payload, Directus or
   EmDash and see that we set one up badly.

## With a little code

7. **shellcheck and actionlint in CI.** The scripts are only checked with
   `bash -n`. Load both with a fixed version and checksum, like the `docs`
   job does with Zola.
   *Done when:* the job is green without switching rules off for whole files.
8. **Addresses of visitors on Fly.** Fly puts an address of the app at the end of
   `X-Forwarded-For` and the visitor into `Fly-Client-IP`. Let the owner name the
   header to trust, in `crates/gesso-server/src/http/rate_limit.rs`.
   *Done when:* tests show that the header counts only when it comes from an
   address in `GESSO_TRUSTED_PROXY`.
9. **Shell completions.** `gesso completions <shell>`, for bash, zsh and fish.
   *Done when:* a test shows that a new flag appears in them by itself, and the
   pull request says how much larger the program gets.
