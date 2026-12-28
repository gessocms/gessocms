#!/bin/sh
# Prepares one more installation of Gesso on a server that runs several, such as
# one for each client of an agency. Run it on the server, with the name of the
# editor and the name of the website:
#
#   deploy/new-site.sh cms.client.example www.client.example
#
# It writes two files into deploy/sites/ and starts nothing: the commands that
# do are shown at the end. Every installation has its own port, data, key and
# accounts. It never replaces a file.
set -eu
cd "$(dirname "$0")"

usage() {
  echo "Usage: deploy/new-site.sh cms.client.example www.client.example" >&2
  echo "The names of the editor and of the website in small letters, without https:// and without a path." >&2
  exit 2
}
[ $# -eq 2 ] || usage
for name in "$1" "$2"; do
  case "$name" in
  '' | *[!a-z0-9.-]* | .* | *. | -* | *..*) usage ;;
  esac
done
[ "$1" != "$2" ] || usage
host=$1
site=$2
dir=sites/$host

if [ -e "$dir" ] || [ -L "$dir" ]; then
  echo "deploy/$dir is there already and stays as it is. It holds the key of that site." >&2
  exit 1
fi

# The next port after the highest one in use. 4848 stays for deploy/.env.
port=4848
for file in sites/*/.env; do
  [ -f "$file" ] || continue
  used=$(sed -n 's/^GESSO_PORT=\([0-9][0-9]*\)$/\1/p' "$file" | tail -n 1)
  [ -n "$used" ] && [ "$used" -gt "$port" ] && port=$used
done
port=$((port + 1))

new() {
  value=$(head -c 24 /dev/urandom | base64)
  [ ${#value} -eq 32 ] || { echo "No random numbers from /dev/urandom." >&2; exit 1; }
}
new; secret=$value
new; setup=$value
new; metrics=$value
# What Docker calls it: letters, digits and lines. A dot becomes a line below,
# so that a.b-c and a-b.c do not share their data.
project=gesso-$(printf %s "$host" | sed 's/-/--/g; s/\./_/g')

umask 077
mkdir -p sites
# Fails when the folder came to be in the meantime.
mkdir "$dir"
set -C
cat >"$dir/.env" <<END
# Written by deploy/new-site.sh for $host. Keep it out of git, and keep a copy
# of GESSO_SECRET in your password manager.
COMPOSE_PROJECT_NAME=$project
GESSO_PORT=$port
GESSO_ORIGIN=https://$host
GESSO_RP_ID=$host
GESSO_SECRET=$secret
GESSO_SETUP_TOKEN=$setup
GESSO_METRICS_TOKEN=$metrics
# 1 builds the image with less memory, see deploy/lean.toml.
LEAN_BUILD=
END
cat >"$dir/Caddyfile" <<END
$host {
	reverse_proxy 127.0.0.1:$port
}

$site {
	# Visitors get the website. The editor answers only at its own name.
	@editor path /editor /editor/* /api/editor/* /api/auth/*
	respond @editor 404
	reverse_proxy 127.0.0.1:$port
}
END

cat <<END
Wrote deploy/$dir/.env and deploy/$dir/Caddyfile. Nothing runs yet.

Save this key in your password manager now. A backup does not contain it, and
without it nobody can read the saved passwords and keys of this site again:

  GESSO_SECRET=$secret

1. Start it. It listens on 127.0.0.1:$port:

  docker compose --env-file deploy/$dir/.env -f deploy/docker-compose.yml up -d

2. Give Caddy both names: add deploy/$dir/Caddyfile to
   /etc/caddy/Caddyfile, then reload Caddy:

  cat deploy/$dir/Caddyfile | sudo tee -a /etc/caddy/Caddyfile
  sudo caddy reload --config /etc/caddy/Caddyfile

3. Open https://$host/editor/ and make the first account with this setup token:

  $setup

4. Under Settings, then Site, enter https://$site, and set up its backups.
END
