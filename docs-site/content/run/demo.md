+++
title = "Run a public demo"
description = "Let anybody try the editor in a copy of a sample site that is deleted after an hour."
weight = 63
[extra]
group = "The server"
+++

`gesso --demo` lets anybody try Gesso without an account. Whoever opens `/demo` gets a copy of a flower shop for themselves and lands on its page with the prices.

<!-- keeps running -->
```sh
gesso --demo --data-dir ./demo --origin https://demo.example.com --rp-id demo.example.com
```

- **Everybody has a copy of their own.** Nobody sees what somebody else wrote. Pages, pictures and feeds of a copy are shown to its visitor only, are marked `noindex` and `private`, and answer nobody else.
- **A copy is deleted after an hour**, or when nobody used it for 20 minutes. When the demo is full, a copy that nobody used for five minutes makes room. Signing out deletes it at once.
- **When there is no place**, `/demo` says so, when to try again, and links to the installation.
- **Your own site is not touched.** The demo works in a folder of its own, `{data_dir}/demo`, and removes it. `--database-url` and `--public-dir` are refused.
- **Nothing leaves the computer.** No mail, webhooks, deploys, AI, feeds or imports. Gesso opens no connection to another computer at all.
- **Nothing comes in from outside.** Public forms take no answers. Invitations, AI apps and keys, preview links, passwords, passkeys, two-step sign-in and an identity provider are switched off. The screens say so. Every address that the demo does not know is refused.
- **Pictures only.** Documents, audio, video, templates and tables are refused.
- **Visitors are editors** who may change the design. They cannot change settings, people or the custom code of a site.
- **Set `--trusted-proxy` behind a proxy.** Without it all visitors count as one address and share its limits.
- **Do not cache it in a CDN.** A rule that caches everything would show pages of one visitor to others.
- **Pages load nothing from other sites**, except embedded videos, maps and calendars.
- **It is idle while nobody is there.** Timers start with the first copy and stop with the last.
- The copies are gone when the program stops.

## Limits

| Limit | One copy | One address | One IPv6 /48 | All |
| --- | --- | --- | --- | --- |
| Copies at the same time | | 30 | 60 | 250 |
| Sent, and written into the database, in one hour | 16 MiB | 48 MiB | 64 MiB | |
| Database | 16 MiB | | | |
| Folder | 64 MiB | | | 2 GiB |
| Published site | 32 MiB | | | |
| Memory | | | | what a container or the computer has, without an eighth and the room for one picture |

With IPv6, a /56 counts as one address. The button on `/demo` works ten times in a row for one address, then once a second. All other requests: 1,500 in a row, then 150 a second. Pictures can have 5 MiB and 12.5 megapixels, enough for a photo of 4032 × 3024. A JPEG with more pixels is kept smaller, and the largest are read one after the other, for all copies together. No new copy is made while the disk has less than 256 MiB free. The memory limit works on Linux.
