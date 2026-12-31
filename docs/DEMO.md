# The public demo

For the maintainer. The demo runs at `https://playground.gessocms.com/demo` since
31 December 2026, on Cloudflare Containers ([deploy/demo/](../deploy/demo/README.md)).
**Nobody from outside has attacked it yet.**

What visitors get and every limit is in the
[docs](../docs-site/content/run/demo.md). In one sentence: whoever
presses the link of the website lands on the prices of a flower shop, in a copy
that only they can see and that is gone after an hour.

## What was measured

On 26 December 2026, commit `db2840f7`, on an Apple M5 (10 cores, 24 GB) with macOS
26, Docker Desktop 29.2.1 and Node 24.24.0. The demo ran as a Linux program for ARM in a
container with one core and 1 GB, without swap, and its data on the disk of the
container. The visitors came from the same Mac. Nothing else was computing in Docker.
Three runs, lowest and highest value:

| 200 visitors who come in the same second | |
| --- | --- |
| Visitors who got a copy | 200 of 200, each time |
| All of them have the editor in front of them after | 10.8 to 11.8 s |
| One visitor, from the link to the editor, median | 2.6 to 3.0 s |
| The slowest visitor | 10.7 to 11.8 s |
| All save a price, publish and look at the page in the same second: all done after | 6.2 to 7.4 s |
| Save a price, median and slowest | 0.5 s, 1.9 to 2.1 s |
| Publish, median and slowest | 1.8 to 2.2 s, 3.9 to 4.7 s |
| The same spread over 20 seconds | no delay to the end |
| 20 photos of 4032 × 3024 at once, one after the other: all done after | 13.2 s |
| Memory with nobody there, with 200 copies, at the most | 42 MiB, 661 to 668 MiB, 766 to 768 MiB |
| Disk with 200 copies | 453 MiB |
| Requests that failed | none. Three photos were asked to wait and sent again |

The 768 MiB are the program alone. With its files in the cache, the container touched
the limit of 1 GB, and the system took cache back. Nothing was killed. The program gives memory
back when copies are idle: after 25 seconds without a request, 200 copies took
342 MiB (an earlier build of the same day).

| Other sizes, one run each | Copies | Everybody else |
| --- | --- | --- |
| 1 core, 1 GB, 320 visitors | 227 | 93 saw the page that says it is full |
| 1 core, 800 MB, 200 visitors | 156 | 44 saw the page that says it is full |
| 1/16 core, 256 MB, 60 visitors | 24 | 36 saw the page that says it is full |

The limit of 250 copies is reached with a little more than 1 GB. Below that, memory
decides.

The ten seconds of the slowest visitor are not computing time. The program holds 1,024
connections at once, and 200 browsers with six each want 1,200. The rest wait until
idle ones are closed after 10 seconds. (Since then, idle ones make room after one second when places
get short. That was not measured again.) After all parts of this version were put
together, the release build for macOS was started directly on the same Mac, once per
line:

| All in the same second | All have the editor after | All have published after | Failed |
| --- | --- | --- | --- |
| 165 visitors, 990 connections | 2.5 s | 2.1 s | nothing |
| 200 visitors, 1,200 connections | 10.7 s | 2.6 s | 48 connections: macOS lets only 128 wait |

A proxy in front of the program needs fewer connections, because it shares them. That
was not tried.

To repeat it: build the program for Linux, start it with
`--demo --trusted-proxy <address of the Docker network>` in a container with `--cpus=1
--memory=1g --memory-swap=1g`, and run
`node scripts/demo-load.mjs http://127.0.0.1:<port> 200 <container> <photo.jpg>`.

## What was not tested

- A real server, a real domain with HTTPS, a CDN or a proxy in front of it, and
  any of the ways below. All of it ran on one computer, over `localhost`.
- An Intel or AMD processor. The program ran on ARM.
- The file of a release. The Linux program here was built without link-time
  optimisation (`lto = "off"`, 64 units, 66 MiB), because the last step of the
  release build needs more memory than the Linux machine on this Mac had. The
  release build for macOS works and has 32.9 MiB.
- Real people, for longer than a few minutes. The hour and the 20 minutes are
  tested with a clock that is moved on, not by waiting.
- The browsers Firefox and Safari. The test in `e2e/tests/demo.e2e.ts` uses
  Chromium.
- A flood of traffic from many addresses. The limits for one address do not help
  there. The host or a CDN has to.

## Before it goes online: a tester from outside

Our own tests try every closed way out and every limit
(`cargo test -p gesso-server --lib demo::`). They were written by the same hands
as the demo. Somebody else has to try. Give them:

1. **A copy of the demo to attack**, on a machine of its own that holds nothing
   else, set up as below, at an address that is not linked anywhere. Not the one
   that goes online later, and tell the host if its rules ask for it.
2. **The commit and the program** that runs there, with its SHA-256. The source is
   public, so they need not guess.
3. **A shell on that machine**, or somebody who reads the log and watches memory,
   disk and connections while they work.
4. **The promises to break**:
   - Somebody sees, changes or learns of the copy of somebody else.
   - Anything leaves the machine: a request, a mail, a name that is looked up.
   - A page of a copy is shown to a person who did not make it, or runs a script
     or a form of its own. That would be spam or phishing on our name.
   - A visitor becomes more than an editor, or stays longer than an hour.
   - A file outside of the folder of the demo is read or written.
   - One person makes it slow, full or unusable for all others with little effort,
     or it stops.
5. **Where to look first**: `crates/gesso-server/src/demo/rules.rs` (the list of
   what is open; everything else is closed), `front.rs` (which copy answers),
   `guests.rs` (the limits), and the upload of pictures.
6. **What is not theirs**: the website, the docs, GitHub, the host itself, and
   floods of traffic.
7. **How to report**: privately, as [SECURITY.md](../SECURITY.md) says. Agree on a
   price, a date and whether they want to be named.

No account, password or key is needed: there is none.

## The same for every way

- **The address is `playground.gessocms.com`.** Visitors see that it is ours, and there is no
  second name to buy. It has a price: if somebody gets the demo onto a block list, a
  browser or a mail filter may block all of `gessocms.com` with it. A name of its own
  would not have that. So the tester from outside comes first, and the demo goes offline
  at the first report of abuse.
- **No sign-in and no cookie for all of `gessocms.com`.** A page on a subdomain can set
  cookies for the whole name. Today the website and the docs have none, and the cookie
  of the demo is only for its own address. If a page with accounts is ever added there,
  its cookies need the prefix `__Host-`.
- **Nothing worth stealing on the machine**: no key of ours, no mail account, no
  other program. The demo makes its secrets when it starts and forgets them.
- **No way out.** The demo opens no connection. The machine should forbid it too, so
  that a mistake in the program stays without effect.
- **No backup.** All of it may be lost at any time.
- **One instance.** Copies live in one program. Two of them would send visitors
  to a copy that the other one has.
- `https://docs.gessocms.com/run/install/` must work before the demo is linked,
  because the button "Install Gesso" leads there.
- **The website** takes the address from `demo` in `website/data/site.json`. Set it
  last, to `https://playground.gessocms.com/demo`.

## Where it can run

Prices are from the providers' own pages, read on 26 December 2026, for one month,
without tax. Look again before you buy.

| | A. Small server | B. Cloudflare Containers | C. Fly.io |
| --- | --- | --- | --- |
| Size | 1 core, 1 GB | 1/4 core, 1 GiB (`basic`) | 1 shared core, 1 GB |
| Price | DigitalOcean $6.00. Hetzner €5.49 (CPX02, 1 core, 1 GB) or €5.99 (CX23, 2 cores, 4 GB) | $5 for the plan. Up to about $25 if it runs and computes all month, see below | $6.70, while it runs. An IPv4 address of its own is $2 more |
| Traffic included | DigitalOcean 1,000 GiB, Hetzner 20 TB | 1 TB in Europe and North America, 500 GB elsewhere | None: $0.02 to $0.12 per GB |
| When nobody is there | Costs the same | Can stop, then costs nothing beyond the plan. The next visitor waits, "often" 1 to 3 seconds says Cloudflare | Can stop |
| Limits for each visitor's address | Work | Work, if the small program in front passes the address on | **Do not work**: see below |
| Work for you | Updates of the system | A small program in front of it, about 30 lines | Little |
| Pages read | [DigitalOcean](https://www.digitalocean.com/pricing/droplets), Hetzner [1](https://www.hetzner.com/cloud/cost-optimized/) and [2](https://www.hetzner.com/cloud/regular-performance/) | [Prices](https://developers.cloudflare.com/containers/pricing/), [API](https://developers.cloudflare.com/containers/container-class/) | [Prices](https://docs.fly.io/about/pricing) |

**Our proposal is A**: it is closest to what was measured, its price does not
depend on visitors, and the operating system can forbid every way out. Hetzner showed
all its small servers as "currently unavailable" on the day we looked.

B in numbers, for 730 hours: memory 730 GiB-hours less 25 that are included, at
$0.0000025 for each GiB-second, is $6.35. Disk, 4 GB, is $0.69. The
processor, if it were busy all the time, is $12.69. With the plan that is $24.73. A
demo that runs a few hours a day costs little more than the plan. Requests of the
program in front and its storage are billed too, beyond what the plan includes; that is
not in these numbers. The size `lite` with 256 MiB is too small. In a
container with 1/16 of a core and 256 MB, photos from a phone were refused for lack of
memory, a visitor waited 27 seconds (median) when 60 came at once, and 24 had a copy.

C needs a change first. Gesso takes the last address in `X-Forwarded-For`, and on Fly
that is an address of the app itself ([deploy/README.md](../deploy/README.md)).
All visitors would count as one and share the limit of 30 copies. A small proxy in
the same machine could set the header from `Fly-Client-IP`. Nobody has written it.

## Steps

**None of these has been carried out.**

### A. A small server

1. Buy the server (Debian 13, 1 core, 1 GB or more). Only your SSH key
   signs in. Let its firewall take in 22, 80 and 443 only.
2. Point the A and AAAA records of `playground.gessocms.com` at it. In Cloudflare as "DNS only":
   through its proxy, all visitors would come from a few addresses and share their limits.
3. Install Caddy and the updates of the system:
   `apt install caddy unattended-upgrades`.
4. Copy the Linux program of a release to `/usr/local/bin/gesso`, after checking it as
   [RELEASING.md](RELEASING.md#check-a-download-by-hand) says.
5. Write `/etc/systemd/system/gesso-demo.service`. With `MemoryMax=800M` about 150
   people fit at once. On a server with 2 GB write `1400M`: then, by calculation, the
   limit of 250 copies decides.

   ```ini
   [Unit]
   Description=Gesso demo
   After=network.target

   [Service]
   ExecStart=/usr/local/bin/gesso --demo --addr 127.0.0.1:4848 --data-dir /var/lib/gesso-demo --origin https://playground.gessocms.com --rp-id playground.gessocms.com --trusted-proxy 127.0.0.1 --log-level warn
   DynamicUser=yes
   StateDirectory=gesso-demo
   Restart=always
   RestartSec=2
   MemoryMax=800M
   MemorySwapMax=0
   LimitNOFILE=65536
   # No way out: only this computer may be talked to.
   IPAddressDeny=any
   IPAddressAllow=localhost
   RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX
   ProtectSystem=strict
   ProtectHome=yes
   PrivateTmp=yes
   PrivateDevices=yes
   NoNewPrivileges=yes
   CapabilityBoundingSet=
   SystemCallFilter=@system-service

   [Install]
   WantedBy=multi-user.target
   ```

6. Replace `/etc/caddy/Caddyfile`. Caddy gets the certificate itself and writes the
   address of the visitor into `X-Forwarded-For`:

   ```
   playground.gessocms.com {
   	encode zstd gzip
   	reverse_proxy 127.0.0.1:4848
   }
   ```

7. `systemctl daemon-reload && systemctl enable --now gesso-demo && systemctl reload caddy`
8. Try it from another network: open `https://playground.gessocms.com/demo`, change a price,
   publish, look. Open the same address in a second browser: it must not show it.
   `curl -I https://playground.gessocms.com/prices/` must lead to `/demo?again`. Open the demo
   from a second network and look into the log that both have an address of their own.
9. Look at `systemctl status gesso-demo` while some of you use it: it shows the
   memory. The load test only accepts a server on its own computer.
10. Let the tester from outside do their work on a second server like this one. Correct
    what they find. Delete that server.
11. Put a check of `https://playground.gessocms.com/healthz` into your monitoring.
12. Set `demo` in `website/data/site.json`.

To take it offline: set `demo` back to `null` first, then
`systemctl disable --now gesso-demo`. For a new version: replace the program and
`systemctl restart gesso-demo`. Everybody who is there loses their copy.

### B. Cloudflare Containers

The Worker is in [`deploy/demo/`](../deploy/demo/).

1. Take the Workers Paid plan. The Worker has to be in the Cloudflare account of the
   website, because `gessocms.com` is there.
2. Write a Worker with one container: the image of the release for `linux/amd64`, pushed
   to Cloudflare's own registry (GitHub's is not in the list of its docs), the
   size `basic`, `enableInternet: false`, port 4848, and the arguments
   `--demo --origin https://playground.gessocms.com --rp-id playground.gessocms.com --trusted-proxy 0.0.0.0/0,::/0`.
   The last one is only right because nothing but the Worker reaches the container.
3. The Worker always asks for the same container by a fixed name, waits until
   `/healthz` answers, removes `X-Forwarded-For` from the request and sets it to
   `CF-Connecting-IP`. It passes on the `Host` of the visitor: examples in Cloudflare's
   docs replace it, and then Gesso refuses everybody with 403.
4. `setInactivityTimeout()` to 20 minutes or more, so that it does not stop while
   somebody reads.
5. Turn off every cache rule for this address.
6. `npx wrangler deploy`, then steps 8 to 12 of A.

It was not tried whether Gesso starts there or how long the first visitor waits. In a
container on the Mac with a quarter of a core and 1 GB, one run each: 20 visitors at once
had the editor after 2.4 s (median), and all were in after 3.9 s. With 200 at once the
median was 21 s, and when all of them published in the same second, half waited for more
than a minute. For a day with many visitors take `standard-1` (1/2 core, 4 GiB) or A.
