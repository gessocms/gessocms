#!/usr/bin/env python3
"""What building the image needs: memory, time and disk, on a computer as small as you say.

    scripts/build-needs.py                                  # as the Dockerfile does it, with all there is
    scripts/build-needs.py --memory 4g --cpus 2             # is a server like this enough?
    scripts/build-needs.py --memory 6g --cpus 2 --lean      # and with `--build-arg LEAN_BUILD=1`?

It compiles the program in a container with the tools of the Dockerfile, with a limit
on memory and without swap. Needs Docker, editor/dist, and the network for the crates.
The dependencies stay in the Docker volume gesso-build-needs, and nothing else stays.
"""
import argparse
import os
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
VOLUME = "gesso-build-needs"
INSIDE = r"""
set -eu
tar --warning=no-unknown-keyword -xf - -C /src
cargo fetch --quiet --locked
( while :; do awk '$1=="anon"{print $2}' /sys/fs/cgroup/memory.stat; sleep 0.5; done > /tmp/anon ) &
watch=$!
started=$(date +%s)
code=0
cargo build --release --locked --offline --target "$(cat /rust-target)" -p gesso 2>/tmp/log || code=$?
ended=$(date +%s)
kill $watch
[ $code = 0 ] || tail -n 12 /tmp/log >&2
sort -n /tmp/anon | tail -1 | awk '{printf "most memory at once  %.1f GiB\n", $1/1073741824}'
echo "time                 $(((ended - started) / 60)) min $(((ended - started) % 60)) s"
du -sm target | awk '{printf "files of the build   %.1f GiB\n", $1/1024}'
[ $code != 0 ] || stat -c '%s' "target/$(cat /rust-target)/release/gesso" | awk '{printf "program              %.1f MiB\n", $1/1048576}'
awk '$1=="oom_kill"{print "killed for memory    " $2 " times"}' /sys/fs/cgroup/memory.events
exit $code
"""

ask = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
ask.add_argument("--memory", help="most memory for the build, such as 4g")
ask.add_argument("--cpus", help="processor cores, such as 2")
ask.add_argument("--lean", action="store_true", help="build as LEAN_BUILD=1 does")
ask.add_argument("--env", action="append", default=[], help="NAME=VALUE for cargo, to try something else")
said = ask.parse_args()

image = "gesso-build-needs"
# The Dockerfile until it takes the source.
tools, _ = (ROOT / "Dockerfile").read_text().split("\nCOPY Cargo.toml Cargo.lock", 1)
lean = ["--build-arg", f"LEAN_BUILD={int(said.lean)}"]
subprocess.run(["docker", "build", "-q", "--target", "builder", "-t", image, *lean, "-f", "-", "."], cwd=ROOT, check=True, input=tools, text=True, stdout=subprocess.DEVNULL)
run = ["docker", "run", "--rm", "-i", "-v", f"{VOLUME}:/usr/local/cargo/registry"]
if said.memory:
    run += ["--memory", said.memory, "--memory-swap", said.memory]
if said.cpus:
    run += ["--cpus", said.cpus]
settings = {"CARGO_INCREMENTAL": "0", "SQLX_OFFLINE": "true", "LIBSQLITE3_FLAGS": "-DSQLITE_DEFAULT_MEMSTATUS=0 -DSQLITE_ENABLE_QPSG"}
settings |= dict(one.split("=", 1) for one in said.env)
for name, value in settings.items():
    run += ["-e", f"{name}={value}"]
files = ["Cargo.toml", "Cargo.lock", "crates", ".sqlx", "templates", "editor/dist"]
# A Mac would add files of its own to the archive.
quiet = {**os.environ, "COPYFILE_DISABLE": "1"}
pack = subprocess.Popen(["tar", "--exclude", "target", "-cf", "-", *files], cwd=ROOT, env=quiet, stdout=subprocess.PIPE)
print(time.strftime("%Y-%m-%d"), f"memory {said.memory or 'all'}, cores {said.cpus or 'all'}", *said.env, "lean" if said.lean else "", flush=True)
code = subprocess.run([*run, image, "sh", "-c", INSIDE], stdin=pack.stdout).returncode
sys.exit(code)
