#!/usr/bin/env node
// Measure the content API of one or more builds of Gesso, in turns, so that
// other work on the computer falls on all of them. See README.md.
//
//   node api.mjs --binary old=../old/gesso --binary new=../target/release/gesso
//     [--posts 100,1000,10000] [--rates 200,1000] [--rounds 3] [--seconds 5]
//     [--only list,item] [--writes 10] [--args "--public-concurrency 1"]
import { cpSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import os from "node:os";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { posts } from "./lib/content.mjs";
import { ask, sleep, until } from "./lib/http.mjs";
import { asProgram } from "./lib/program.mjs";
import gesso from "./systems/gesso/system.mjs";

const { values: flags } = parseArgs({
  options: {
    binary: { type: "string", multiple: true },
    posts: { type: "string", default: "100,1000,10000" },
    rates: { type: "string", default: "200,1000" },
    rounds: { type: "string", default: "3" },
    seconds: { type: "string", default: "5" },
    port: { type: "string", default: "4984" },
    only: { type: "string" },
    writes: { type: "string", default: "0" },
    args: { type: "string", default: "" },
    out: { type: "string" },
  },
});
const numbers = (text) => text.split(",").map(Number);
const builds = (flags.binary ?? []).map((b) => b.split("=")).map(([name, path]) => ({ name, path: path ?? name }));
if (!builds.length) {
  console.error("usage: node api.mjs --binary <name>=<gesso> [--binary …]");
  process.exit(2);
}
const here = fileURLToPath(new URL(".", import.meta.url));
const kept = `${process.env.BENCH_TMP ?? `${here}out`}/api`;
const [seconds, writes, port] = [flags.seconds, flags.writes, flags.port].map(Number);
// A site without an address has no feeds.
const named = ["--site-url", "https://bench.example"];
const say = (text) => console.error(`== ${text}`);

/** A data folder with `count` posts, made once. */
async function filled(count) {
  const data = `${kept}/${count}`;
  if (existsSync(`${data}/ready`)) return data;
  say(`write ${count} posts`);
  rmSync(data, { recursive: true, force: true });
  mkdirSync(data, { recursive: true });
  const all = posts(count);
  const place = asProgram(builds[0].path, port, { data, more: named });
  await place.start();
  await until(`${place.url}/healthz`);
  const { api, site } = await gesso.setup({ url: place.url, posts: all });
  await api(`/sites/${site}/metrics`, { enabled: true }, "PUT");
  const last = all.at(-1);
  await until(place.url + gesso.website.post(last), (text) => text.includes(last.title));
  await until(`${place.url}/blog/feed.xml`);
  await place.stop();
  writeFileSync(`${data}/ready`, site);
  return data;
}

const ITEMS = "/api/v1/collections/posts/items";
const words = (count) => posts(Math.min(count, 200)).map((p) => p.title.split(" ")[2]);
const every = (count, path) => Array.from({ length: count }, (_, i) => path(`post-${String(i + 1).padStart(4, "0")}`));
const KINDS = {
  "list": () => [`${ITEMS}?limit=10&sort=-title`],
  "newest": () => [`${ITEMS}?limit=10&sort=-publishedAt`],
  "item": (n) => every(n, (slug) => `${ITEMS}/${slug}`),
  "filter": () => [`${ITEMS}?limit=10&filter[title][contains]=ba`],
  "search": (n) => words(n).map((word) => `${ITEMS}?limit=10&filter[title][contains]=${word}`),
  // Nobody asked any of these before, so there is nothing to give again.
  "unknown": () => Array.from({ length: 6000 }, (_, i) => `${ITEMS}?limit=10&sort=-title&filter[title][ne]=${i}`),
  "all": (n) => Array.from({ length: Math.ceil(n / 10) }, (_, i) => i), // filled in below
  "graphql": () => [`/graphql?query=${encodeURIComponent("{posts(first:10,sort:PUBLISHED_DESC){totalCount items{slug data{title body}}}}")}`],
  "same": () => [`${ITEMS}?limit=10&sort=-title`],
  "feed": () => ["/blog/feed.xml"],
  "page": (n) => every(n, (slug) => `/blog/${slug}`),
};
const kinds = flags.only?.split(",") ?? Object.keys(KINDS);

/** Every page of the list, one cursor after the other. */
async function pages(url) {
  const all = [];
  for (let next = ""; next !== null && all.length < 200;) {
    const path = `${ITEMS}?limit=10&sort=-title${next && `&cursor=${next}`}`;
    all.push(path);
    next = (await ask(url + path)).json.page.nextCursor;
  }
  return all;
}

/** Page views, as a website that counts them writes them. */
function visitors(url, site) {
  let going = writes > 0;
  const done = (async () => {
    for (let n = 0; going; n++) {
      const view = `00000000-0000-4000-8000-${String(n).padStart(12, "0")}`;
      await fetch(`${url}/metrics/${site}`, { method: "POST", headers: { "content-type": "application/json", origin: url }, body: JSON.stringify({ view, metric: "view", value: 1, slug: "" }) }).then((a) => a.arrayBuffer()).catch(() => {});
      await sleep(1000 / writes);
    }
  })();
  return () => { going = false; return done; };
}

const rows = [];
for (const count of numbers(flags.posts)) {
  const data = await filled(count);
  for (let round = 0; round < Number(flags.rounds); round++) {
    // The one that comes first changes.
    for (const build of round % 2 ? builds.toReversed() : builds) {
      const own = `${kept}/run-${port}`;
      rmSync(own, { recursive: true, force: true });
      cpSync(data, own, { recursive: true });
      const place = asProgram(build.path, port, { data: own, more: named.concat(flags.args.split(" ").filter(Boolean)) });
      await place.start();
      await until(`${place.url}/blog/feed.xml`);
      const still = await place.usage();
      for (const kind of kinds) {
        const paths = kind === "all" ? await pages(place.url) : KINDS[kind](count);
        const asked = {};
        if (kind === "same") for (const path of paths) asked[path] = `If-None-Match: ${(await fetch(place.url + path)).headers.get("etag")}`;
        for (const rate of [...numbers(flags.rates), null]) {
          await place.load({ paths, ask: asked, seconds: 0.5, connections: 4 });
          const stop = visitors(place.url, readFileSync(`${data}/ready`, "utf8"));
          const before = await place.usage();
          const run = await place.load({ paths, ask: asked, seconds, connections: rate ? 128 : 32, rate });
          const after = await place.usage();
          await stop();
          rows.push({
            count, round, build: build.name, kind, ...run,
            cpuPerThousandMs: Math.round((after.cpuMs - before.cpuMs) / (run.sent / 1000)),
            memoryMiB: Math.round(after.memory / 2 ** 20), idleMiB: Math.round(still.memory / 2 ** 20),
          });
          const r = rows.at(-1);
          say([count, round, build.name, kind, rate ?? "most", `${r.perSecond}/s`, `p50 ${r.p50} p95 ${r.p95} p99 ${r.p99}`, `failed ${r.failed}/${r.sent}`, `cpu ${r.cpuPerThousandMs}`, `${r.memoryMiB} MiB`].join("  "));
        }
      }
      await place.stop();
      rmSync(own, { recursive: true, force: true });
    }
  }
}

const file = flags.out ?? `${here}out/api.json`;
writeFileSync(file, `${JSON.stringify({ date: new Date().toISOString(), cpu: os.cpus()[0].model, seconds, writes, args: flags.args, rows }, null, 1)}\n`);
// Median of the rounds, with the least and the most in brackets.
const spread = (list) => {
  const sorted = list.toSorted((a, b) => a - b);
  const [low, middle, high] = [0, Math.floor(sorted.length / 2), sorted.length - 1].map((i) => sorted[i]);
  return low === high ? `${middle}` : `${middle} (${low}–${high})`;
};
console.log("| posts | question | per second | build | answered | p50 ms | p95 ms | p99 ms | failed | CPU ms per 1,000 | MiB |\n|---:|---|---:|---|---:|---:|---:|---:|---:|---:|---:|");
for (const key of new Set(rows.map((r) => JSON.stringify([r.count, r.kind, r.rate, r.build])))) {
  const [count, kind, rate, build] = JSON.parse(key);
  const same = rows.filter((r) => JSON.stringify([r.count, r.kind, r.rate, r.build]) === key);
  const of = (what) => spread(same.map(what));
  console.log(`| ${[count, kind, rate ?? "most", build, of((r) => r.perSecond), of((r) => r.p50), of((r) => r.p95), of((r) => r.p99), of((r) => Number((100 * r.failed / r.sent).toFixed(1))).concat(" %"), of((r) => r.cpuPerThousandMs), of((r) => r.memoryMiB)].join(" | ")} |`);
}
