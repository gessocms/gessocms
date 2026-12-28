#!/usr/bin/env node
// Measure systems, one at a time and in turns. See README.md.
//
//   node run.mjs all|<system>… [--posts 500,10000] [--rounds 3] [--quick] [--keep]
//                [--browser <chromium> [--only-browser]] [--only-rest] [--built] [--files <folder>]
//                [--linux <gesso>] [--beside <command>] [--binary <gesso> [--port <port>]]
//
// Writes results/<time>/: a file for each system and size, what a save costs, and the
// tables made from them (report.mjs).
import { execFileSync, spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import os from "node:os";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { gunzipSync } from "node:zlib";
import { LINE, browse } from "./lib/browser.mjs";
import { LIST, POSTS, write } from "./lib/content.mjs";
import { inContainers, saveSpeed } from "./lib/docker.mjs";
import { PAGE, each, sleep, until } from "./lib/http.mjs";
import { asProgram } from "./lib/program.mjs";

const here = fileURLToPath(new URL(".", import.meta.url));
const { values: flags, positionals: given } = parseArgs({
  allowPositionals: true,
  options: {
    quick: { type: "boolean" },
    keep: { type: "boolean" },
    rounds: { type: "string" },
    // How many posts, one size after the other.
    posts: { type: "string", default: `${POSTS},10000` },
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
    // Files a setup would load from the internet, when they are here: cache-enabler.1.8.17.zip.
    files: { type: "string" },
    binary: { type: "string" },
    port: { type: "string", default: "4984" },
  },
});
const names = given.join() === "all" ? readdirSync(`${here}systems`).filter((id) => existsSync(`${here}systems/${id}/system.mjs`)).sort() : given;
const sizes = flags.posts.split(",").map(Number);
if (!names.length || names.some((id) => !existsSync(`${here}systems/${id}/system.mjs`)) || sizes.some((n) => !(n >= LIST * 2))) {
  console.error("usage: node run.mjs all|<folder in systems/>… [--posts 500,10000] [--rounds <n>] [--quick] [--keep] [--binary <gesso>]");
  process.exit(2);
}
if (flags["only-browser"] && !flags.browser) throw new Error("--only-browser needs --browser <Chromium>");
if (flags["only-rest"] && flags.browser) throw new Error("--only-rest opens no browser");
if (flags.binary && names.join() !== "gesso") throw new Error("--binary is for gesso");

// A quick run finds mistakes in a setup. Its numbers are not worth keeping.
const planFor = (count) => {
  const plan = flags.quick
    ? { rounds: 1, starts: 1, settle: 3, idle: 5, warmup: 1, seconds: 2, rates: [50, 500], edits: 2, news: 2 }
    : { rounds: 3, starts: 3, settle: 20, idle: 60, warmup: 5, seconds: 10, rates: [50, 500, 2000], edits: 5, news: 5 };
  // With many posts one rate is enough to see whether their number matters.
  if (count > 2000 && !flags.quick) plan.rates = [500];
  if (flags["only-browser"]) Object.assign(plan, { starts: 0, settle: 0, idle: 10, warmup: 0, seconds: 0, rates: [], edits: 0, news: 0 });
  if (flags["only-rest"]) Object.assign(plan, { warmup: 0, seconds: 0, rates: [], edits: 0, news: 0 });
  if (flags.rounds) plan.rounds = Number(flags.rounds);
  return plan;
};
let plan = planFor(sizes[0]);
const started = new Date().toISOString();
const results = `${here}results/${started.slice(0, 16).replace(/[:T]/g, "-")}${flags.quick ? "-quick" : ""}/`;

if (flags.linux) {
  const folder = `${here}out/program/`;
  mkdirSync(`${folder}data`, { recursive: true });
  copyFileSync(flags.linux, `${folder}gesso`);
  copyFileSync(`${here}systems/gesso/program.Dockerfile`, `${folder}Dockerfile`);
  process.env.BENCH_GESSO = folder;
  // Here, as --built builds nothing. It takes no other image and nothing from the internet.
  execFileSync("docker", ["build", "--quiet", "--tag", "bench/gesso:local", folder], { stdio: ["ignore", "ignore", "inherit"] });
}

const plugin = "cache-enabler.1.8.17.zip";
mkdirSync(`${here}out`, { recursive: true });
if (flags.files && existsSync(`${flags.files}/${plugin}`)) copyFileSync(`${flags.files}/${plugin}`, `${here}out/${plugin}`);

// What program.mjs wrote beside the program, if it is about this one.
const sha = flags.linux && createHash("sha256").update(readFileSync(flags.linux)).digest("hex");
let program = null;
if (flags.linux) {
  program = { sha256: sha, bytes: readFileSync(flags.linux).length };
  const about = existsSync(`${flags.linux}.json`) ? JSON.parse(readFileSync(`${flags.linux}.json`, "utf8")) : {};
  if (about.sha256 === sha) Object.assign(program, about);
}

// The posts of the size that is measured now, and those that come online meanwhile.
let posts;
let later;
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
  const count = own.length;
  const place = flags.binary ? asProgram(flags.binary, Number(flags.port)) : inContainers(id, system, { built: flags.built });
  const { url } = place;
  const kinds = ["website", "api"].filter((kind) => system[kind]);
  const result = {
    system: system.name,
    version: system.version,
    setup: system.setup_notes,
    settings: system.settings ?? [],
    cannot: system.cannot ?? {},
    quick: Boolean(flags.quick),
    containers: !flags.binary,
    commit,
    machine: { cpu: os.cpus()[0].model, cores: os.cpus().length, memoryGiB: Math.round(os.totalmem() / 2 ** 30), system: `${os.type()} ${os.release()} ${os.arch()}` },
    started,
    posts: count,
    plan,
    line: LINE,
    pages: {},
    rounds: [],
  };
  const it = { id, system, posts: own, place, kinds, result, newest: own.at(-1), later: later.map((p) => ({ ...p })) };
  say(`${system.name}: start and fill with ${count} posts`);
  open.push(it);
  const from = performance.now();
  try {
    await system.prepare?.({ posts: own });
    await place.start();
    await until(url + (system.ready ?? "/healthz"), undefined, { limit: 3_600_000, alive: place.alive });
    await system.setup({ url, posts: own, exec: place.exec, run: place.run, logs: place.logs, built: flags.built });
    await until(url + system[kinds[0]].post(it.newest), (text) => text.includes(it.newest.title));
    result.place = place.describe();
    if (flags.linux && id === "gesso") {
      result.setup = result.setup.replace("Built from source.", `A program built before (${program.profile ?? "nobody wrote down how"}), in a container with nothing else.`);
      result.program = program;
    }
    for (const kind of kinds) {
      const { post, list } = system[kind];
      for (const p of [own[0], own[Math.floor(count / 2)], it.newest]) {
        result.pages[`${kind} post`] = await look(url, post(p), [p.title, `End of post ${p.number}.`]);
      }
      // The ten newest posts, and from an API with their whole text.
      result.pages[`${kind} list`] = await look(url, list, own.slice(-LIST).flatMap((p) => [p.title, ...(kind === "api" ? [`End of post ${p.number}.`] : [])]));
    }
    await place.stop();
    await lookups(it);
  } catch (error) {
    // It belongs into the table that a system did not get through this.
    result.failed = String(error.message).slice(0, 500);
    save(it);
    await finish(it);
    open.splice(open.indexOf(it), 1);
    throw error;
  }
  result.fillSeconds = Math.round((performance.now() - from) / 1000);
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
    await system.retitle?.({ url, post: newest, title: newest.title, exec: place.exec, order: place.order });
    if (flags.browser) await browse(flags.browser, { system, url, post: posts[Math.floor(posts.length / 2) + 1] });
  } finally {
    names = heard();
  }
  if (names.length) throw new Error(`looks up ${names.join(", ")}, and waits five seconds for each here: name them under extra_hosts in its compose.yml`);
}

async function measure({ system, posts, later, place, kinds, result, newest }, order) {
  const { url } = place;
  const round = { date: new Date().toISOString(), order, startMs: [], load: {}, editMs: {}, editAnswerMs: {}, newMs: {}, failed: {} };
  const seen = system[kinds[0]];
  // One that is not changed, so that its title is known.
  const calm = posts[Math.floor(posts.length / 2) + 1];
  /** What fails is written down, and the rest goes on. */
  const attempt = async (what, work) => {
    say(`${system.name}: ${what}`);
    try {
      await work();
    } catch (error) {
      failed = true;
      round.failed[what] = String(error.message).slice(0, 500);
      say(`${system.name}, ${what}: ${error.stack}`);
    }
  };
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

  /** The load, and what the system needed for it: processor time, and the most memory of a look every second. */
  const load = async (more) => {
    const before = await place.usage();
    let most = before.memory;
    let going = true;
    const looking = (async () => {
      while (going) {
        most = Math.max(most, (await place.usage()).memory);
        await sleep(1000);
      }
    })();
    looking.catch(() => {});
    let run;
    try {
      run = await place.load({ seconds: plan.seconds, ...more });
    } finally {
      going = false;
    }
    await looking;
    const after = await place.usage();
    const cpuMs = after.cpuMs - before.cpuMs;
    return {
      ...run,
      cpuPercentOfOneCore: Number((cpuMs / (10 * run.seconds)).toFixed(1)),
      cpuMsPerThousand: Number((cpuMs / (Math.max(1, run.sent - run.failed) / 1000)).toFixed(1)),
      memoryMiB: mib(Math.max(most, after.memory)),
    };
  };

  let edits = 0;
  const retitle = async (kind) => {
    const n = edits++;
    let post = posts[(n * 37) % posts.length];
    if (post === calm) post = posts[0];
    const title = `Edited ${kind} ${order} ${n} ${newest.title}`;
    await system.retitle({ url, post, title, exec: place.exec, order: place.order });
    return { post, title };
  };
  for (const kind of kinds) {
    const { post, list } = system[kind];
    // All posts in turn, so that a cache of one page is no help.
    for (const [name, paths] of [["post", posts.map(post)], ["list", [list]]]) {
      await attempt(`load, ${kind} ${name}`, async () => {
        // Each address once, so that every cache is full, and then all together.
        await each(paths, 4, (path) => fetch(url + path, { headers: PAGE }).then((a) => a.arrayBuffer()));
        await place.load({ paths, seconds: plan.warmup, connections: 8 });
        const runs = [await load({ paths, connections: 32, threads: 2 })];
        round.load[`${kind} ${name}`] = runs;
        const most = runs[0].perSecond;
        for (const rate of plan.rates) {
          await sleep(1000);
          // More than it can answer only says how long the queue got.
          runs.push(rate < most ? await load({ paths, connections: 128, rate }) : { rate, tooMany: true });
        }
        if (name === "post") {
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
          let run;
          try {
            run = await load({ paths, connections: 32, threads: 2 });
          } finally {
            going = false;
          }
          await changing;
          runs.push({ ...run, whileChanging: true, changes });
        }
      });
    }
  }
  round.afterLoadMiB = mib((await place.usage()).memory);

  // For the website and for the API on their own: the one says nothing about the other.
  for (const kind of kinds) {
    const { post: address, list } = system[kind];
    await attempt(`change a title, ${kind}`, async () => {
      round.editMs[kind] = [];
      round.editAnswerMs[kind] = [];
      for (let i = 0; i < plan.edits; i++) {
        const from = performance.now();
        const { post, title } = await retitle(kind);
        round.editAnswerMs[kind].push(Math.round(performance.now() - from));
        await until(url + address(post), (text) => text.includes(title), { every: 5 });
        round.editMs[kind].push(Math.round(performance.now() - from));
      }
    });
    await attempt(`publish a new post, ${kind}`, async () => {
      round.newMs[kind] = [];
      for (let i = 0; i < plan.news; i++) {
        const post = later.shift();
        const from = performance.now();
        await system.add({ url, post, exec: place.exec, order: place.order });
        const answer = Math.round(performance.now() - from);
        // At its own address with its last words, and then in the list of the newest.
        await until(url + address(post), (text) => text.includes(`End of post ${post.number}.`), { every: 5 });
        const page = Math.round(performance.now() - from);
        await until(url + list, (text) => text.includes(post.title), { every: 5 });
        round.newMs[kind].push({ answer, page, list: Math.round(performance.now() - from) });
      }
    });
  }
  if (flags.browser) await browsing();
  result.rounds.push(round);

  async function browsing() {
    await attempt("open pages in a browser", async () => {
      round.browser = await browse(flags.browser, { system, url, post: calm });
      if (system.admin) round.browser.adminOverLine = (await browse(flags.browser, { system, url, post: calm, pages: false, line: LINE })).admin;
    });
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
  mkdirSync(results, { recursive: true });
  const file = `${results}${id}-${result.posts}${flags.binary ? "-program" : ""}.json`;
  writeFileSync(file, `${JSON.stringify(result, null, 1)}\n`);
  return file;
}

async function finish({ place, system }) {
  if (flags.keep) say(`${system.name} stays at ${place.url}`);
  else await place.remove();
}

const open = [];
for (const signal of ["SIGINT", "SIGTERM"]) {
  process.once(signal, () => {
    say("stopped, removing what was started");
    for (const it of open) finish(it);
    process.exit(130);
  });
}

/** All systems with one number of posts, in turns, and then they are gone. */
async function compare(count) {
  plan = planFor(count);
  ({ first: posts, later } = write(`${here}out`, count, plan.rounds * plan.news * 2));
  const all = [];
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
          say(`${count} posts, round ${round + 1} of ${plan.rounds}: ${it.system.name}`);
          await measure(it, round + 1);
        } catch (error) {
          failed = true;
          (it.result.troubles ??= []).push({ round: round + 1, error: String(error.message).slice(0, 500) });
          say(`${it.system.name}, round ${round + 1}: ${error.stack}`);
        } finally {
          say(`written to ${save(it)}`);
          await it.place.stop();
          free();
        }
      }
    }
  } finally {
    // The next size starts from nothing, and `--keep` leaves the last one there.
    const last = count === sizes.at(-1);
    for (const it of all) {
      if (last) await finish(it);
      else await it.place.remove();
      open.splice(open.indexOf(it), 1);
    }
  }
}

for (const count of sizes) await compare(count);
if (names.includes("gesso") && !flags.binary && !flags["only-browser"] && !flags["only-rest"]) {
  const free = await beside();
  try {
    say("Gesso: what a save costs");
    const found = saveSpeed({ built: flags.built, rounds: flags.quick ? 1 : 5, posts: flags.quick ? 20 : 1000 });
    writeFileSync(`${results}save-speed.json`, `${JSON.stringify({ kind: "save-speed", quick: Boolean(flags.quick), commit: program?.commit ?? commit, started, ...found }, null, 1)}\n`);
  } catch (error) {
    failed = true;
    say(`what a save costs: ${error.stack}`);
  } finally {
    free();
  }
}
if (!flags.binary && existsSync(results)) {
  const tables = execFileSync(process.execPath, [`${here}report.mjs`, results], { encoding: "utf8", maxBuffer: 1 << 26 });
  writeFileSync(`${results}README.md`, tables);
  say(`tables in ${results}README.md`);
}
process.exit(failed ? 1 : 0);
