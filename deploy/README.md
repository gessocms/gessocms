# Deploy files

| Folder or file | For | How it was made |
| --- | --- | --- |
| `docker-compose.yml`, `Caddyfile`, `nginx.conf` | Your own server, see [the docs](https://docs.gessocms.com/run/internet/) | Tested as described below |
| `new-site.sh` | One more site on your own server, see [the docs](https://docs.gessocms.com/run/agency/) | The script is tested, and that Compose accepts what it writes |
| `gesso.service` | A Linux server without Docker, see [the docs](https://docs.gessocms.com/run/install/#on-a-linux-server-without-docker) | From the documentation of systemd |
| `railway/` | [Railway](https://railway.com) | From the documentation of the host |
| `render/` | [Render](https://render.com) | From the documentation of the host |
| `fly/` | [Fly.io](https://fly.io) | From the documentation of the host |
| `coolify/` | [Coolify](https://coolify.io) | From the documentation of the host |
| `casaos/` | [CasaOS](https://casaos.zimaspace.com) and ZimaOS | From the documentation of the host |
| `demo/` | [Cloudflare Containers](https://developers.cloudflare.com/containers/) for playground.gessocms.com | Worker + one `gesso --demo` container; see that folder's README and [docs/DEMO.md](../docs/DEMO.md) |

For your own server: on December 26, 2026, on one computer, `deploy/make-env.sh` was tried, the image was built with `LEAN_BUILD=1`, and `docker-compose.yml` started it. `nginx.conf` was tried there too, with Gesso 0.0.1, nginx 1.30.9 and a certificate made there: the editor and the published site answered on their addresses.

The files for Railway, Render, Fly, Coolify and CasaOS were written from the
documentation of each host in December 2026, and use the image
`ghcr.io/gessocms/gessocms`. We have not run them at each host ourselves. If you use one, please
say how it went in an issue: the host, the date and what you had to change.

## The same everywhere

- **One instance.** Gesso keeps everything in SQLite and in files. It needs one
  disk at `/data`, and two copies must never share it.
- **The address.** `GESSO_ORIGIN` is the exact address of the editor, with
  `https://` and without a path, and `GESSO_RP_ID` its host name. The editor
  answers to no other name. If the page does not open, look there first.
- **The first owner.** Open the address and enter the setup token. It is in the
  log of the first start, unless you set `GESSO_SETUP_TOKEN`.
- **`GESSO_SECRET`** encrypts the passwords and keys that are saved in Gesso. Keep a
  copy outside of the host: a backup is of little use without it.
- **Backups.** A snapshot of the disk is not a backup you control. See
  [Back up and restore](https://docs.gessocms.com/run/backup/).
- **Always on.** Scheduled publishing, webhooks and mail need a running
  program. Do not let the host put it to sleep.
- **A version.** The files say `latest`. Put a version there once it works, so
  that you decide when to update.

## Addresses of visitors

Gesso limits sign-in attempts and requests for each address. Behind the proxy of
a host it only knows the address of that proxy until `GESSO_TRUSTED_PROXY` names
it, and then it takes the **last** entry of `X-Forwarded-For`. Until then all
visitors share one limit, which is safe, but a busy site can reach it, and
somebody who guesses passwords can lock out others.

The files leave the setting out, because we found no host that documents both the
addresses of its proxies and what the last entry is. The log names the address
of the proxy when it ignores the header for the first time. On Fly the last entry is an
address of your own app, so the setting would not help there.

## Root in the container

The image runs as a user without rights (65532). Railway, Render and Fly
attach a disk that belongs to root, or do not say whom it belongs to, and the
image has no shell that could change that. The files for these three start Gesso
as root inside of its container. The image holds no other program, but this is
one wall less than on your own server. If your host lets that user write to the
disk, remove the `USER` line.

CasaOS makes its folder as root, so its file starts Gesso as root too, with
`user: "0:0"`. Its port is open on every address of the box, because the reverse
proxy is often another app there. Do not forward that port in your router.
