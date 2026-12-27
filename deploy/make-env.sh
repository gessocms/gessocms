#!/bin/sh
# Writes deploy/.env, which docker-compose.yml beside it reads: the address of
# the editor and the secrets. Run it once, on the server, with that address:
#
#   deploy/make-env.sh cms.example.com
#
# It never replaces a file: a site cannot be read with another key than its own.
set -eu
cd "$(dirname "$0")"

host=${1:-}
case "$host" in
'' | *[!a-z0-9.-]* | .* | *. | -*)
  echo "Usage: deploy/make-env.sh cms.example.com" >&2
  echo "The name of the editor in small letters, without https:// and without a path." >&2
  exit 2
  ;;
esac
if [ -e .env ] || [ -L .env ]; then
  echo "deploy/.env is there already and stays as it is. It holds the key of your site." >&2
  exit 1
fi

new() {
  value=$(head -c 24 /dev/urandom | base64)
  [ ${#value} -eq 32 ] || { echo "No random numbers from /dev/urandom." >&2; exit 1; }
}
new; secret=$value
new; setup=$value
new; metrics=$value

umask 077
# Fails when the file came to be in the meantime.
set -C
cat >.env <<END
# Written by deploy/make-env.sh. Keep it out of git, and keep a copy of
# GESSO_SECRET in your password manager.
GESSO_ORIGIN=https://$host
GESSO_RP_ID=$host
GESSO_SECRET=$secret
GESSO_SETUP_TOKEN=$setup
GESSO_METRICS_TOKEN=$metrics
# 1 builds the image with less memory, see deploy/lean.toml.
LEAN_BUILD=
END

cat <<END
Wrote deploy/.env. Only you can read it. Docker Compose does so by itself.

Save this key in your password manager now. A backup does not contain it, and
without it nobody can read the saved passwords and keys again:

  GESSO_SECRET=$secret

For the first account you need this setup token:

  $setup
END
