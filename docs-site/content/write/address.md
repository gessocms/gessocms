+++
title = "Rename, move or delete a page"
description = "Change the name or the web address of a page, make it the home page, or take it away."
weight = 11
[extra]
picture = "The More menu of a page in the list of pages"
caption = "The same entries are in the Menu while the page is open."
group = "Pages and posts"
+++

1. **Open Pages and choose More on the page**
2. **Choose what to do**

<!-- picture -->

| Choose | What happens |
| --- | --- |
| **Rename or change address** | The new name and address reach visitors when you publish. The old address then leads to the new one. |
| **Make home page** | The page stands at `/`. The one that was there gets another address. |
| **Unpublish** | Visitors do not see it any more. The draft stays. |
| **Move to trash** | It goes offline at once. You can bring it back. |

## Name and address

**Rename or change address** is in the page's **Menu** and under **More** on its card in **Pages**. The address follows the same rules as for a new page. On a live page the new name and address reach visitors when you publish, and the old address then leads to the new one.

**Make home page**, in the same two places, puts a published page at `/`. The page that was there gets the address back that it had before, or a free one if it never had another.

The page with an empty slug is what visitors see at `/`. Choose another with **Make home page**, see [Name and address](#name-and-address). If you unpublish it or move it to the trash, Gesso warns you and offers another published page for its place. Without one, `/` shows the name of the site with links to its published pages, and all other pages stay up.

## Trash

**Move to trash** is under **More** on a page's card in **Pages**, and in the **Pages** tab of the editor. If visitors can see the page, Gesso asks first, because it goes offline at once.

**Trash**, at the top of **Pages**, lists the pages you moved there. **Restore** brings one back as a draft, so visitors see it again once you publish it. Its [old addresses](#old-addresses) then work again too. Only an owner can choose **Delete forever**, which also deletes the page's saved versions, comments and reviews.

## Old addresses

When you change the address of a published page and publish it again, the old address keeps working: it leads to the new one. The same goes for an item with an address of its own, and for all items when you change the address of their content type. Rename it several times and every old address goes straight to the current one. If a page takes an address that was a redirect, the page wins. While a page or an item is offline or in the trash it keeps its old addresses, but they lead nowhere, unless something else stands at one of them by now: then they lead there. They work again once it is restored and published, except those that something else has taken since.

The menu, the button in the header, and links on your own pages and posts stay with the page they were made for. When its address changes they lead to the new one, in every language, and they still do when another page takes the old address.

Say you rename the prices of last year from `/prices/` to `/prices-2026/`, and make a new page at `/prices/`. Menus and links keep leading to the page of last year. Once you unpublish that page or move it to the trash, they lead to the new one, and so does `/prices-2026/` for visitors. If you publish the old page again, it gets its address and its links back.

You can also enter up to 25 addresses under **Old web addresses** in **Google and sharing** of the destination page, one per line. For example, enter `/old-studio` to send visitors from `/old-studio/` to the current page. An old address may look different from the addresses Gesso makes, because it often comes from another system: `/2019/03/My_Post.html` and `/?p=12` are fine. It can be up to 512 characters long, with one query. If two match, the one with the query wins, then the same spelling, then the same words in other capitals. An old address never hides a page, a file of the site or a reserved name such as `/media`. Gesso says what is in the way.

Gesso itself answers with HTTP 301. An export and a deploy carry the same rules in `_redirects`, which Cloudflare Pages and Netlify apply, and a script-free HTML refresh with a link in each old folder for every other host. If you want a real 301 there, configure the server or CDN. Hosts cannot tell queries apart, so an address such as `/?p=12` works only where Gesso itself serves the site. The publish panel names the old addresses that a connected host cannot forward. Verify the deployed response with `curl -I https://example.com/old-studio/`. To remove a redirect, delete the address and publish the destination again.

Renaming a published page redirects its old address by itself. You can also enter up to 25 addresses the page had before, for example on another system, under **Old web addresses**, one per line. Gesso answers with a 301. Exports and deploys carry `_redirects` (forced 301s for Cloudflare Pages and Netlify) and a script-free HTML refresh in each old folder. Other hosts need a 301 at the CDN. See [Old addresses](#old-addresses).

## If it went wrong

- **The address is taken?** Gesso says by what. Choose another, or change the other page first.
- **An old link leads nowhere?** Enter the old address under **Old web addresses** in **Google and sharing** of the page it should lead to, and publish.
- **The home page is gone?** Make another page the home page. Until then `/` lists your pages.
