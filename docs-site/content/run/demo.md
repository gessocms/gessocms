+++
title = "Run a public demo"
description = "Let anybody try the editor on a sample site that starts over every hour."
weight = 63
[extra]
group = "The server"
+++

<!-- not run: keeps running; crates/gesso/tests/demo.rs starts and uses a demo -->
```sh
gesso --demo --data-dir ./demo --origin https://demo.example.com --rp-id demo.example.com
```

- **It starts over every hour**, counted from the first visitor, or five minutes after it is full. All guests share one site and see what others do. If no new site can be made, for example on a full disk, the old one is removed all the same. `/demo` then says so, and Gesso tries again when somebody comes, at most once a minute.
- **Your own site is not touched.** The demo works in a folder of its own, `{data_dir}/demo`, and removes it. `--database-url` and `--public-dir` are refused.
- **Nothing leaves the computer.** No mail, webhooks, deploys, AI or feeds. Of an imported file, only its texts and the pictures inside it come in. Gesso opens no connection to another computer at all.
- **Guests are editors.** They can publish inside the demo. They cannot change settings, people or the custom code of a site.
- **Nobody gets in from outside.** AI apps and keys, preview links, passwords, passkeys, two-step sign-in and an identity provider are switched off, and so is the key for AI. Guests see these screens with a sentence that says so. Every address that the demo does not know is refused.
- **Set `--trusted-proxy` behind a proxy.** Without it all visitors count as one address and share its limits.
- **Do not cache it in a CDN.** Pages and files of visitors are for people who came through `/demo`, and must be gone after the hour. Gesso marks them as `private`; a rule that caches everything would ignore that.
- **Pages load nothing from other sites**, except embedded videos, maps and calendars. A picture from another address can be put on a page, but browsers do not load it. Web fonts from other sites are refused.
- **It is idle while nobody is there.** Timers and background work start with the first guest.
- Search engines are told not to list it.
- **Keep 1.5 GB of disk free** for it.

## Limits

| Limit | One guest | One address | One IPv6 /48 | All |
| --- | --- | --- | --- | --- |
| Guests at the same time | | 30 | 60 | 300 |
| Sent, and written into the database, in one hour | 24 MiB | 48 MiB | 64 MiB | 128 MiB |

With IPv6, a /56 counts as one address. A guest who did nothing for five minutes makes room when somebody else needs the place. The button on `/demo` works ten times in a row for one address, then once a second. Pictures can have 5 MiB and 12.5 megapixels, enough for a photo of 4032 × 3024, and the largest are read one after the other. Other files can have 2 MiB, the files of one import 16 MiB, the database 96 MiB, the published site 128 MiB. Once the folder of the site has 512 MiB, nothing more is stored.
