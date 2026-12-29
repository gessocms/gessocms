+++
title = "Gesso and Ghost"
description = "When Ghost is the better choice, when Gesso is, and where each statement comes from."
weight = 39
[extra]
group = "Move to Gesso"
+++

Written by the people who make Gesso, on December 26, 2026, about Ghost as its own pages describe it. Something wrong? [Tell us](https://github.com/gessocms/gessocms/issues).

## Stay with Ghost if

- you send newsletters, or readers pay you. [Ghost is made for that](https://github.com/TryGhost/Ghost), and Gesso has neither.
- your readers sign in or comment.
- your posts should be followed from the [open social web](https://ghost.org/changelog/6/).
- you want it hosted by the people who make it, or a version that has been in use for years. The first release of Gesso came out in December 2026.

## Look at Gesso if

- the website is more than posts: you want to build pages by hand and see them while you do.
- you want one program and one folder, without a database server.
- somebody has to approve changes, or several pages have to go online together.
- you need the site in more than one language.

## Side by side

| | Gesso | Ghost |
| --- | --- | --- |
| Needs on the server | One program. The database is a file in its folder. | [Node.js, MySQL 8 and nginx, with at least 1 GB of memory](https://docs.ghost.org/install/ubuntu), or [Docker with Ghost, Caddy and MySQL](https://docs.ghost.org/install/docker) |
| Members, paid subscriptions, newsletters | No | [Yes](https://github.com/TryGhost/Ghost) |
| Count of visits | Yes, on your own server | [Yes, and it needs an account at Tinybird when you host it yourself](https://docs.ghost.org/install/docker) |
| Layout of a page | Built in the editor | From a [theme](https://docs.ghost.org/themes), which is code |
| Fields of your own | Yes, [content types](@/build/content-types.md) | Not described. [Its docs name posts, pages and tags](https://docs.ghost.org/publishing). |
| License | AGPL, version 3 | [MIT](https://github.com/TryGhost/Ghost/blob/main/LICENSE) |

The license of Ghost asks less of you than ours when you change the program.

We make no statement about speed here. A [first comparison](https://github.com/gessocms/gessocms/blob/main/docs/benchmarks/README.md) says what was measured and how, where Ghost did better, and what was not measured.

## Move

[Move from Ghost](@/run/ghost.md) says what comes along and what does not.
