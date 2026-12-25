#!/usr/bin/env node
// Measure one system. See README.md.
//
//   node run.mjs <system> [--quick] [--keep] [--binary <gesso> [--port <port>]]
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import os from "node:os";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { gunzipSync } from "node:zlib";
import { LIST, POSTS, write } from "./lib/content.mjs";
import { inContainers } from "./lib/docker.mjs";
import { sleep, until } from "./lib/http.mjs";
import { asProgram } from "./lib/program.mjs";

const here = fileURLToPath(new URL(".", import.meta.url));
const { values: flags, positionals: [id] } = parseArgs({
  allowPositionals: true,
  options: {
    quick: { type: "boolean" },
    keep: { type: "boolean" },
    binary: { type: "string" },
    port: { type: "string", default: "4984" },
  },
});
if (!id || !existsSync(`${here}systems/${id}/system.mjs`)) {
  console.error("usage: node run.mjs <folder in systems/> [--quick] [--keep] [--binary <gesso>]");
  process.exit(2);
}
if (flags.binary && id !== "gesso") throw new Error("--binary is for gesso");

// A quick run finds mistakes in a setup. Its numbers are not worth keeping.
const plan = flags.quick
  ? { starts: 2, settle: 3, idle: 5, warmup: 1, seconds: 2, rounds: 1, rates: [50, 500], edits: 3 }
  : { starts: 5, settle: 60, idle: 60, warmup: 10, seconds: 20, rounds: 3, rates: [50, 500, 2000], edits: 10 };

const system = (await import(`./systems/${id}/system.mjs`)).default;
const place = flags.binary ? asProgram(flags.binary, Number(flags.port)) : inContainers(id, system);
const { url } = place;
const posts = write(`${here}out`);
const median = (list) => list.toSorted((a, b) => a - b)[Math.floor(list.length / 2)];
const say = (text) => console.error(`== ${text}`);
const kinds = ["website", "api"].filter((kind) => system[kind]);
const seen = system[kinds[0]];

/** What one address sends: that it is the right thing, and how large it is. */
async function look(path, wanted) {
  // Twice, as some systems fill a cache first.
  for (let i = 0; i < 2; i++) await fetch(url + path).then((a) => a.arrayBuffer());
  const { request } = await import("node:http");
  const answer = await new Promise((resolve, reject) => {
    request(url + path, { headers: { "accept-encoding": "gzip" } }, (res) => {
      const parts = [];
      res.on("data", (part) => parts.push(part)).on("end", () => resolve({ res, body: Buffer.concat(parts) }));
    }).on("error", reject).end();
  });
  const { res, body } = answer;
  if (res.statusCode !== 200) throw new Error(`${path}: ${res.statusCode}`);
  const text = (res.headers["content-encoding"] === "gzip" ? gunzipSync(body) : body).toString();
  for (const part of wanted) if (!text.includes(part)) throw new Error(`${path} does not contain "${part}"`);
  return { bytes: Buffer.byteLength(text), sent: body.length, compressed: res.headers["content-encoding"] ?? null };
}

const result = {
  system: system.name,
  version: system.version,
  setup: system.setup_notes,
  quick: Boolean(flags.quick),
  containers: !flags.binary,
  date: new Date().toISOString(),
  machine: { cpu: os.cpus()[0].model, cores: os.cpus().length, memoryGiB: Math.round(os.totalmem() / 2 ** 30), system: `${os.type()} ${os.release()} ${os.arch()}` },
  posts: POSTS,
  plan,
  pages: {},
  load: {},
};
try {
  result.commit = execFileSync("git", ["rev-parse", "HEAD"], { cwd: here, encoding: "utf8" }).trim();
  if (execFileSync("git", ["status", "--porcelain"], { cwd: here, encoding: "utf8" })) result.commit += " with changes";
} catch { /* a download without git */ }

try {
  say(`${system.name}: start and fill with ${POSTS} posts`);
  await system.prepare?.({ posts });
  await place.start();
  await until(url + (system.ready ?? "/healthz"), undefined, { limit: 600_000 });
  await system.setup({ url, posts, exec: place.exec, run: place.run, logs: place.logs });
  const newest = posts.at(-1);
  await until(url + seen.post(newest), (text) => text.includes(newest.title));
  result.place = place.describe();

  say("check that every address has its content");
  for (const kind of kinds) {
    const { post, list } = system[kind];
    for (const p of [posts[0], posts[Math.floor(POSTS / 2)], newest]) {
      result.pages[`${kind} post`] = await look(post(p), [p.title, `End of post ${p.number}.`]);
    }
    const shown = posts.slice(-LIST);
    // The order of a list is up to the system, its length is not.
    result.pages[`${kind} list`] = await look(list, [kind === "website" ? "Post 0" : '"', ...(system.newestFirst === false ? [] : [shown.at(-1).title])]);
  }

  say(`start again ${plan.starts} times`);
  const starts = [];
  for (let i = 0; i < plan.starts; i++) {
    await place.stop();
    const from = performance.now();
    await place.resume();
    await until(url + seen.post(newest), (text) => text.includes(newest.title), { every: 5 });
    starts.push(performance.now() - from);
  }
  result.startMs = { median: Math.round(median(starts)), all: starts.map(Math.round) };

  say(`nobody there for ${plan.settle + plan.idle} s`);
  await sleep(plan.settle * 1000);
  const before = await place.usage();
  await sleep(plan.idle * 1000);
  const after = await place.usage();
  result.idle = {
    memoryMiB: Number((after.memory / 2 ** 20).toFixed(1)),
    cpuPercentOfOneCore: Number(((after.cpuMs - before.cpuMs) / (plan.idle * 10)).toFixed(3)),
  };

  for (const kind of kinds) {
    const { post, list } = system[kind];
    // All posts in turn, so that a cache of one page is no help.
    for (const [name, paths] of [["post", posts.map(post)], ["list", [list]]]) {
      say(`load: ${kind} ${name}`);
      await place.load({ paths, seconds: plan.warmup, connections: 8 });
      const runs = [];
      for (const rate of [...plan.rates, null]) {
        const rounds = [];
        for (let i = 0; i < plan.rounds; i++) rounds.push(await place.load({ paths, seconds: plan.seconds, connections: rate ? 128 : 32, rate }));
        rounds.sort((a, b) => (rate ? a.p99 - b.p99 : a.perSecond - b.perSecond));
        const middle = rounds[Math.floor(rounds.length / 2)];
        runs.push({ ...middle, spread: rounds.map((r) => (rate ? r.p99 : r.perSecond)) });
      }
      result.load[`${kind} ${name}`] = runs;
    }
  }
  result.afterLoad = { memoryMiB: Number(((await place.usage()).memory / 2 ** 20).toFixed(1)) };

  // For the website and for the API on their own: the one says nothing about the other.
  result.editMs = system.retitle ? {} : null;
  for (const kind of system.retitle ? kinds : []) {
    say(`change a title ${plan.edits} times until it is there: ${kind}`);
    const edits = [];
    for (let i = 0; i < plan.edits; i++) {
      const post = posts[(i * 37) % POSTS];
      const title = `Edited ${kind} ${i} ${post.title}`;
      const from = performance.now();
      await system.retitle({ url, post, title, exec: place.exec });
      await until(url + system[kind].post(post), (text) => text.includes(title), { every: 5 });
      edits.push(performance.now() - from);
    }
    result.editMs[kind] = { median: Math.round(median(edits)), all: edits.map(Math.round) };
  }

  mkdirSync(`${here}results`, { recursive: true });
  const file = `${here}results/${id}${flags.binary ? "-program" : ""}${flags.quick ? "-quick" : ""}.json`;
  writeFileSync(file, `${JSON.stringify(result, null, 2)}\n`);
  say(`written to ${file}`);
} finally {
  if (flags.keep) say(`still running at ${url}`);
  else await place.remove();
}
