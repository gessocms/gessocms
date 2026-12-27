#!/usr/bin/env node
// Measure systems, one at a time and in turns. See README.md.
//
//   node run.mjs <system>… [--rounds 3] [--quick] [--keep] [--beside <command>]
//                [--browser <chromium> [--only-browser]] [--only-rest] [--built] [--linux <gesso>]
//                [--binary <gesso> [--port <port>]]
import { execFileSync, spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import os from "node:os";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { gunzipSync } from "node:zlib";
import { browse } from "./lib/browser.mjs";
import { LIST, POSTS, write } from "./lib/content.mjs";
import { inContainers } from "./lib/docker.mjs";
import { PAGE, each, sleep, until } from "./lib/http.mjs";
import { asProgram } from "./lib/program.mjs";

const here = fileURLToPath(new URL(".", import.meta.url));
const { values: flags, positionals: names } = parseArgs({
  allowPositionals: true,
  options: {
    quick: { type: "boolean" },
    keep: { type: "boolean" },
    rounds: { type: "string" },
    // Runs during each measurement: for example a lock that keeps other work on
    // this computer away. It says a line when it is ready, and ends with its input.
    beside: { type: "string" },
    // Opens pages and the screen to change a post in this Chromium.
    browser: { type: "string" },
    // Only that. The results are files of their own.
    "only-browser": { type: "boolean" },
    // Only starting, and what it needs while nobody is there. Files of their own too.
    "only-rest": { type: "boolean" },
    // Take the images that are here, build none and load none.
    built: { type: "boolean" },
    // A program for Linux to put into the container, instead of building the image.
    linux: { type: "string" },
    binary: { type: "string" },
    port: { type: "string", default: "4984" },
  },
});
if (!names.length || names.some((id) => !existsSync(`${here}systems/${id}/system.mjs`))) {
  console.error("usage: node run.mjs <folder in systems/>… [--rounds <n>] [--quick] [--keep] [--binary <gesso>]");
  process.exit(2);
}
if (flags["only-browser"] && !flags.browser) throw new Error("--only-browser needs --browser <Chromium>");
if (flags["only-rest"] && flags.browser) throw new Error("--only-rest opens no browser");
if (flags.binary && names.join() !== "gesso") throw new Error("--binary is for gesso");

// A quick run finds mistakes in a setup. Its numbers are not worth keeping.
const plan = flags.quick
  ? { rounds: 1, starts: 1, settle: 3, idle: 5, warmup: 1, seconds: 2, rates: [50, 500], edits: 2 }
  : { rounds: 3, starts: 3, settle: 30, idle: 60, warmup: 5, seconds: 15, rates: [50, 500, 2000], edits: 5 };
if (flags["only-browser"]) Object.assign(plan, { starts: 0, settle: 0, idle: 10, warmup: 0, seconds: 0, rates: [], edits: 0 });
if (flags["only-rest"]) Object.assign(plan, { warmup: 0, seconds: 0, rates: [], edits: 0 });
if (flags.rounds) plan.rounds = Number(flags.rounds);

if (flags.linux) {
  const folder = `${here}out/program/`;
  mkdirSync(folder, { recursive: true });
  copyFileSync(flags.linux, `${folder}gesso`);
  copyFileSync(`${here}systems/gesso/program.Dockerfile`, `${folder}Dockerfile`);
  process.env.BENCH_GESSO = folder;
}

const posts = write(`${here}out`);
const say = (text) => console.error(`${new Date().toTimeString().slice(0, 8)} ${text}`);
const mib = (bytes) => Number((bytes / 2 ** 20).toFixed(1));
let failed = false;

const git = (...words) => execFileSync("git", words, { cwd: here, encoding: "utf8" }).trim();
let commit = null;
try {
  commit = git("rev-parse", "HEAD") + (git("status", "--porcelain") ? " with changes" : "");
} catch { /* a download without git */ }

async function beside() {
  if (!flags.beside) return () => {};
  const child = spawn(flags.beside, { shell: true, stdio: ["pipe", "pipe", "inherit"] });
  await new Promise((resolve, reject) => {
    child.stdout.once("data", resolve);
    child.once("exit", (code) => reject(new Error(`${flags.beside} ended with ${code}`)));
  });
  return () => child.stdin.end();
}

/** How busy this whole computer was, in percent of all its cores. */
function computer() {
  const now = () => os.cpus().reduce(([busy, all], { times: t }) => {
    const sum = t.user + t.nice + t.sys + t.irq + t.idle;
    return [busy + sum - t.idle, all + sum];
  }, [0, 0]);
  const [busy, all] = now();
  return () => {
    const [b, a] = now();
    return Number(((100 * (b - busy)) / (a - all)).toFixed(1));
  };
}

/** What one address sends: that it is the right thing, and how large it is. */
async function look(url, path, wanted) {
  // Twice, as some systems fill a cache first.
  for (let i = 0; i < 2; i++) await fetch(url + path, { headers: PAGE }).then((a) => a.arrayBuffer());
  const { request } = await import("node:http");
  const { res, body } = await new Promise((resolve, reject) => {
    request(url + path, { headers: { ...PAGE, "accept-encoding": "gzip" } }, (res) => {
      const parts = [];
      res.on("data", (part) => parts.push(part)).on("end", () => resolve({ res, body: Buffer.concat(parts) }));
    }).on("error", reject).end();
  });
  if (res.statusCode !== 200) throw new Error(`${path}: ${res.statusCode}`);
  const text = (res.headers["content-encoding"] === "gzip" ? gunzipSync(body) : body).toString();
  for (const part of wanted) if (!text.includes(part)) throw new Error(`${path} does not contain "${part}"`);
  return { bytes: Buffer.byteLength(text), sent: body.length, compressed: res.headers["content-encoding"] ?? null };
}

/** Start a system, fill it, check it, and leave it stopped. */
async function fill(id) {
  const system = (await import(`./systems/${id}/system.mjs`)).default;
  // What a system remembers about a post, such as its ID, is its own.
  const own = posts.map((p) => ({ ...p }));
  const place = flags.binary ? asProgram(flags.binary, Number(flags.port)) : inContainers(id, system, { built: flags.built });
  const { url } = place;
  const kinds = ["website", "api"].filter((kind) => system[kind]);
  const result = {
    system: system.name,
    version: system.version,
    setup: system.setup_notes,
    quick: Boolean(flags.quick),
    containers: !flags.binary,
    commit,
    machine: { cpu: os.cpus()[0].model, cores: os.cpus().length, memoryGiB: Math.round(os.totalmem() / 2 ** 30), system: `${os.type()} ${os.release()} ${os.arch()}` },
    posts: POSTS,
    plan,
    pages: {},
    rounds: [],
  };
  const it = { id, system, posts: own, place, kinds, result, newest: own.at(-1) };
  say(`${system.name}: start and fill with ${POSTS} posts`);
  open.push(it);
  try {
    await system.prepare?.({ posts: own });
    await place.start();
    await until(url + (system.ready ?? "/healthz"), undefined, { limit: 600_000, alive: place.alive });
    await system.setup({ url, posts: own, exec: place.exec, run: place.run, logs: place.logs });
    await until(url + system[kinds[0]].post(it.newest), (text) => text.includes(it.newest.title));
    result.place = place.describe();
    if (flags.linux && id === "gesso") {
      result.setup = result.setup.replace("Built from source.", "A program built before, in a container with Debian.");
      result.program = { sha256: createHash("sha256").update(readFileSync(flags.linux)).digest("hex"), bytes: readFileSync(flags.linux).length };
    }
    for (const kind of kinds) {
      const { post, list } = system[kind];
      for (const p of [own[0], own[Math.floor(POSTS / 2)], it.newest]) {
        result.pages[`${kind} post`] = await look(url, post(p), [p.title, `End of post ${p.number}.`]);
      }
      // The ten newest posts, and from an API with their whole text.
      result.pages[`${kind} list`] = await look(url, list, own.slice(-LIST).flatMap((p) => [p.title, ...(kind === "api" ? [`End of post ${p.number}.`] : [])]));
    }
    await place.stop();
    await lookups(it);
  } catch (error) {
    await finish(it);
    throw error;
  }
  await place.stop();
  return it;
}

/** Start it once more, use everything that is measured, and see that it waits for no name. */
async function lookups({ system, posts, place, kinds, newest }) {
  if (!place.watch) return;
  const { url } = place;
  await place.resume();
  const heard = place.watch();
  let names;
  try {
    await until(url + system[kinds[0]].post(newest), (text) => text.includes(newest.title));
    for (const kind of kinds) {
      for (const path of [system[kind].post(newest), system[kind].list]) await fetch(url + path, { headers: PAGE }).then((a) => a.arrayBuffer());
    }
    // With the title that it has already.
    await system.retitle?.({ url, post: newest, title: newest.title, exec: place.exec });
    if (flags.browser) await browse(flags.browser, { system, url, post: posts[POSTS / 2 + 1] });
  } finally {
    names = heard();
  }
  if (names.length) throw new Error(`looks up ${names.join(", ")}, and waits five seconds for each here: name them under extra_hosts in its compose.yml`);
}

async function measure({ system, posts, place, kinds, result, newest }, order) {
  const { url } = place;
  const round = { date: new Date().toISOString(), order, startMs: [], load: {}, editMs: {} };
  const seen = system[kinds[0]];
  if (flags["only-browser"]) return inBrowser();

  say(`${system.name}: start ${plan.starts} times`);
  for (let i = 0; i < plan.starts; i++) {
    if (i) await place.stop();
    const from = performance.now();
    await place.resume();
    await until(url + seen.post(newest), (text) => text.includes(newest.title), { every: 5 });
    round.startMs.push(Math.round(performance.now() - from));
  }

  say(`${system.name}: nobody there for ${plan.settle + plan.idle} s`);
  await sleep(plan.settle * 1000);
  const others = computer();
  const [from, before] = [performance.now(), await place.usage()];
  await sleep(plan.idle * 1000);
  const after = await place.usage();
  const passed = performance.now() - from;
  const cpu = (then, now) => Number(((100 * (now.cpuMs - then.cpuMs)) / passed).toFixed(3));
  round.idle = {
    memoryMiB: mib(after.memory),
    withFilesMiB: mib(after.withFiles ?? after.memory),
    cpuPercentOfOneCore: cpu(before, after),
    // The same for each container.
    parts: after.parts && Object.fromEntries(Object.entries(after.parts).map(([name, part]) =>
      [name, { memoryMiB: mib(part.memory), cpuPercentOfOneCore: cpu(before.parts[name], part) }])),
    // Nothing of ours runs in this minute, so this is other work.
    computerBusyPercent: others(),
  };

  if (flags["only-rest"]) return void result.rounds.push(round);

  let edits = 0;
  const retitle = async (kind) => {
    const n = edits++;
    const post = posts[(n * 37) % POSTS];
    const title = `Edited ${kind} ${order} ${n} ${newest.title}`;
    await system.retitle({ url, post, title, exec: place.exec });
    return { post, title };
  };
  for (const kind of kinds) {
    const { post, list } = system[kind];
    // All posts in turn, so that a cache of one page is no help.
    for (const [name, paths] of [["post", posts.map(post)], ["list", [list]]]) {
      say(`${system.name}: load, ${kind} ${name}`);
      // Each address once, so that every cache is full, and then all together.
      await each(paths, 4, (path) => fetch(url + path, { headers: PAGE }).then((a) => a.arrayBuffer()));
      const load = (more) => place.load({ paths, seconds: plan.seconds, ...more });
      await load({ seconds: plan.warmup, connections: 8 });
      const runs = [await load({ connections: 32, threads: 2 })];
      const most = runs[0].perSecond;
      for (const rate of plan.rates) {
        await sleep(1000);
        // More than it can answer only says how long the queue got.
        runs.push(rate < most ? await load({ connections: 128, rate }) : { rate, tooMany: true });
      }
      if (name === "post" && system.retitle) {
        // Caches are empty again after a change. The time of a change is measured below.
        let going = true;
        let changes = 0;
        const changing = (async () => {
          while (going) {
            const next = performance.now() + 1000;
            await retitle(kind);
            changes++;
            await sleep(Math.max(0, next - performance.now()));
          }
        })();
        changing.catch(() => {});
        const run = await load({ connections: 32, threads: 2 });
        going = false;
        await changing;
        runs.push({ ...run, whileChanging: true, changes });
      }
      round.load[`${kind} ${name}`] = runs;
    }
  }
  round.afterLoadMiB = mib((await place.usage()).memory);

  // For the website and for the API on their own: the one says nothing about the other.
  for (const kind of system.retitle ? kinds : []) {
    say(`${system.name}: change a title ${plan.edits} times until it is there, ${kind}`);
    round.editMs[kind] = [];
    for (let i = 0; i < plan.edits; i++) {
      const from = performance.now();
      const { post, title } = await retitle(kind);
      await until(url + system[kind].post(post), (text) => text.includes(title), { every: 5 });
      round.editMs[kind].push(Math.round(performance.now() - from));
    }
  }
  result.rounds.push(round);
  if (flags.browser) await browsing();

  async function browsing() {
    say(`${system.name}: open pages in a browser`);
    // One that was not changed, so that its title is known.
    round.browser = await browse(flags.browser, { system, url, post: posts[POSTS / 2 + 1] });
  }

  async function inBrowser() {
    await place.resume();
    await until(url + seen.post(newest), (text) => text.includes(newest.title));
    const others = computer();
    await sleep(plan.idle * 1000);
    round.idle = { computerBusyPercent: others() };
    // Everything was asked before, as after the load of a whole run.
    for (const kind of kinds) await each([...posts.map(system[kind].post), system[kind].list], 4, (path) => fetch(url + path, { headers: PAGE }).then((a) => a.arrayBuffer()));
    await browsing();
    result.rounds.push(round);
  }
}

function save({ id, result }) {
  mkdirSync(`${here}results`, { recursive: true });
  const file = `${here}results/${id}${flags.binary ? "-program" : ""}${flags["only-browser"] ? "-browser" : flags["only-rest"] ? "-rest" : ""}${flags.quick ? "-quick" : ""}.json`;
  writeFileSync(file, `${JSON.stringify(result, null, 1)}\n`);
  return file;
}

async function finish({ place, system }) {
  if (flags.keep) say(`${system.name} stays at ${place.url}`);
  else await place.remove();
}

const all = [];
const open = [];
for (const signal of ["SIGINT", "SIGTERM"]) {
  process.once(signal, () => {
    say("stopped, removing what was started");
    for (const it of open) finish(it);
    process.exit(130);
  });
}
try {
  for (const id of names) {
    const free = await beside();
    try {
      all.push(await fill(id));
    } catch (error) {
      failed = true;
      say(`${id} left out: ${error.stack}`);
    } finally {
      free();
    }
  }
  for (let round = 0; round < plan.rounds; round++) {
    // Another one is first each time, and every second round goes backwards.
    const at = Math.floor((round * all.length) / plan.rounds);
    const turn = [...all.slice(at), ...all.slice(0, at)];
    for (const it of round % 2 ? turn.reverse() : turn) {
      const free = await beside();
      try {
        say(`round ${round + 1} of ${plan.rounds}: ${it.system.name}`);
        await measure(it, round + 1);
        say(`written to ${save(it)}`);
      } catch (error) {
        failed = true;
        say(`${it.system.name}, round ${round + 1}: ${error.stack}`);
        if (it.result.rounds.length) save(it);
      } finally {
        await it.place.stop();
        free();
      }
    }
  }
} finally {
  for (const it of all) await finish(it);
}
process.exit(failed ? 1 : 0);
