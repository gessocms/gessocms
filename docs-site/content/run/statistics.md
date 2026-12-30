+++
title = "Count visits"
description = "See which pages people open and how fast they are. Without cookies, and off until you turn it on."
weight = 43
[extra]
picture = "The statistics of a site with visits by day and by page"
caption = "Numbers can be too high or too low: read them as estimates."
group = "Set it up"
+++

1. **Open Home, then Statistics**
2. **Choose Count visits**
   Gesso adds a small script to the website. Find out first whether your law asks visitors for consent.

<!-- picture -->

3. **Come back after some days**
   **Speed** shows how long pages took for real visitors.

To end it, choose **Stop counting and delete the numbers**.

## What is counted

Counting starts off. As owner, open **Statistics** and choose **Count visits**. Gesso adds the script to the site it serves and rebuilds it; there is no tag to paste. If you serve a `gesso publish` folder from your own web server, forward `POST /metrics/{site_id}` to Gesso on the same origin, preserving the host. ZIP downloads and deploys to static hosts leave the script out. Turn it on only if your consent rules allow it.

The script sends one page view per document load and measures loading (LCP), interaction latency (INP) and layout shifts (CLS). The random ID joins readings from the same load. A reload counts again. The script ignores browsers signaling Do Not Track or Global Privacy Control. It sends no cookies, query parameters, fragments or persistent visitor IDs. It also sends the homepage or one simple URL slug, so views can be shown per page. The reporting database stores the day, site, view ID, readings and the ID of the matching published page or item. The later pages of a list count for its first. Tags added by hand before continue to work. Server access logs are separate.

Open a tracked page, interact with it and switch tabs, then open **Statistics → Speed**. It shows the 75th percentile and sample count for each metric. Missing readings display a dash. Browsers may omit metrics, particularly INP on pages without interactions. The report includes up to 90 UTC days. On an Apple M5, a site with 20,000 posts answered for 90 days in 0.2 seconds with 100,000 stored views, and in about 3 seconds with a million. Older data is pruned when a new view arrives. **Stop counting and delete the numbers** clears the site’s measurements and takes the script out of the served site.

The UTC chart includes zero-view days. **Every day as a number** opens an accessible table. Under **Views by page**, select a page to filter the chart and ratings, then **All pages** to reset. Unassigned traffic includes older tags and unknown or removed pages. Ratings use the [Core Web Vitals thresholds](https://web.dev/articles/defining-core-web-vitals-thresholds) on unrounded readings. Check sample sizes before drawing conclusions.

The collector accepts public input. Apply request limits at the public proxy and treat results as estimates. Counts can include automated visits and exclude visitors blocking scripts.

## If it went wrong

- **There are no numbers?** Your own browser asks not to be tracked, or the website is on another host. That one leaves the script out.
- **There is a dash instead of a number?** Not every browser measures everything, and some values need a click on the page.

## Another service

As owner, open **Statistics → Visitors → Count with another service**, choose a service and paste its ID. Gesso writes the tag and allows that service, and nothing else, in the site's security policy.

| Service | ID |
| --- | --- |
| Plausible | The domain, or the `pa-…` code from its script address |
| Fathom | Site ID, such as `ABCDEFGH` |
| Umami Cloud | Website ID (UUID) |
| GoatCounter | The first part of `code.goatcounter.com` |
| Simple Analytics | Empty, or the domain |
| Google tag | `G-…` or `GT-…`. Tag Manager containers (`GTM-…`) are refused, here and in the code for the head of every page: they can load any script. |
| Cloudflare Web Analytics | The site token |

Self-hosted copies of these services are not supported. **Code for the head of every page** under **Design → Colors and fonts → Icon and web font** still takes meta and verification tags. After you save, it lists every tag that was left out and why.

## How much your team did

**Statistics → Your work** counts page creation, kept edits, and publishes for 7 / 30 / 90 UTC days. It measures editorial work, not visitors.
