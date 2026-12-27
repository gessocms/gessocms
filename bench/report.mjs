#!/usr/bin/env node
// Print results as Markdown: the median of all rounds, and in brackets the
// least and the most. It sorts by name and names no winner.
//
//   node report.mjs [folder] [--quick] [--only-browser | --only-rest]
import { readdirSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";

const { values: flags, positionals: [given] } = parseArgs({ allowPositionals: true, options: { quick: { type: "boolean", default: false }, "only-browser": { type: "boolean", default: false }, "only-rest": { type: "boolean", default: false } } });
// A run of only one part has nothing for the other tables.
const part = flags["only-browser"] ? "browser" : flags["only-rest"] ? "rest" : "whole";
const partOf = ({ plan }) => (plan.seconds ? "whole" : plan.starts ? "rest" : "browser");
const whole = part === "whole";
const folder = given ? `${given}/` : fileURLToPath(new URL("results/", import.meta.url));
const all = readdirSync(folder)
  .filter((name) => name.endsWith(".json"))
  .map((name) => JSON.parse(readFileSync(folder + name, "utf8")))
  .filter((r) => r.quick === flags.quick && r.containers && r.rounds.length && partOf(r) === part)
  .sort((a, b) => a.system.localeCompare(b.system));
if (!all.length) {
  console.error("No full run in containers yet. Quick runs and runs without containers are left out.");
  process.exit(1);
}
if (new Set(all.map((r) => JSON.stringify([r.machine, r.place.docker, r.place.engine]))).size > 1) {
  console.error("These results come from different machines and cannot stand in one table.");
  process.exit(1);
}

const digits = (n) => (n >= 100 ? 0 : n >= 10 ? 1 : 2);
const short = (n) => (n >= 1000 ? Math.round(n).toLocaleString("en-US") : String(Number(n.toFixed(digits(n)))));
/** "median (least–most)", or only one number when they are the same. */
const spread = (list, unit = "") => {
  const sorted = list.filter((n) => n !== null && n !== undefined).toSorted((a, b) => a - b);
  if (!sorted.length) return "";
  const middle = sorted.length % 2 ? sorted[(sorted.length - 1) / 2] : (sorted[sorted.length / 2 - 1] + sorted[sorted.length / 2]) / 2;
  const [low, high] = [short(sorted[0]), short(sorted.at(-1))];
  return `${short(middle)}${unit}${low === high ? "" : ` (${low}–${high})`}`;
};
const table = (head, rows, align = "---:") => {
  if (!rows.length) return;
  console.log(`| ${head.join(" | ")} |\n| ${head.map((_, i) => (i ? align : "---")).join(" | ")} |`);
  for (const row of rows) console.log(`| ${row.join(" | ")} |`);
  console.log();
};

const { machine, place, plan } = all[0];
const days = [...new Set(all.flatMap((r) => r.rounds.map((round) => round.date.slice(0, 10))))].sort();
console.log(`${machine.cpu}, ${machine.cores} cores, ${machine.memoryGiB} GiB, ${machine.system}. Docker ${place.docker}: ${place.engine}. ${all[0].posts} posts. ${days.join(" and ")}.`);
console.log(`Rounds: ${all.map((r) => `${r.system} ${r.rounds.length}`).join(", ")}.\n`);
table(["System", "Version", "Setup"], all.map((r) => [r.system, r.version === "this checkout" ? r.commit : r.version, r.setup]), "---");

if (part === "rest") {
  console.log("### At rest, and starting\n");
  table(["", "Memory, nobody there", "Processor, nobody there", "Start"], all.map((r) => [r.system, spread(r.rounds.map((x) => x.idle.memoryMiB), " MiB"),
    spread(r.rounds.map((x) => x.idle.cpuPercentOfOneCore), " %"), spread(r.rounds.flatMap((x) => x.startMs), " ms")]));
}
if (part !== "browser") {
  const several = all.filter((r) => Object.keys(r.rounds[0].idle.parts ?? {}).length > 1);
  if (several.length) console.log("### Each container at rest\n");
  table(["", "Container", "Memory", "Processor"], several.flatMap((r) => Object.keys(r.rounds[0].idle.parts).map((name) =>
    [r.system, name, spread(r.rounds.map((x) => x.idle.parts[name].memoryMiB), " MiB"), spread(r.rounds.map((x) => x.idle.parts[name].cpuPercentOfOneCore), " %")])));
}
if (whole) console.log("### At rest, starting, and a change\n");
table(["", "Memory, nobody there", "Memory after the load", "Processor, nobody there", "Start", "A change is on the website after", "in the API after"], !whole ? [] : all.map((r) => {
  const of = (what) => r.rounds.flatMap(what);
  const change = (kind) => {
    const times = of((round) => round.editMs[kind] ?? []);
    return times.length ? spread(times, " ms") : "";
  };
  return [r.system, spread(of((x) => x.idle.memoryMiB), " MiB"), spread(of((x) => x.afterLoadMiB), " MiB"), spread(of((x) => x.idle.cpuPercentOfOneCore), " %"),
    spread(of((x) => x.startMs), " ms"), change("website"), change("api")];
}));

for (const [title, key] of [["A post on the website", "website post"], ["The list on the website", "website list"], ["A post from the content API", "api post"], ["The list from the content API", "api list"]]) {
  const some = all.filter((r) => whole && r.pages[key]);
  if (!some.length) continue;
  const runs = (r, which) => r.rounds.flatMap((round) => (round.load[key] ?? []).filter(which));
  const failed = (list) => {
    const [bad, sent] = [list.reduce((n, l) => n + l.failed, 0), list.reduce((n, l) => n + l.sent, 0)];
    return bad ? `, ${bad} of ${sent} failed` : "";
  };
  const most = (list) => (list.length ? `${list.some((l) => l.generatorBusy > 0.8) ? "at least " : ""}${spread(list.map((l) => l.perSecond))}${failed(list)}` : "");
  const changing = some.some((r) => runs(r, (l) => l.whileChanging).length);
  console.log(`### ${title}\n`);
  table(["", "Size, sent", "Answers per second at most", ...(changing ? ["while a title changes every second"] : []), ...plan.rates.map((rate) => `${rate.toLocaleString("en-US")} per second: median, 95 %, 99 % (ms)`)], some.map((r) => [
    r.system,
    `${short(r.pages[key].bytes / 1024)} KiB, ${short(r.pages[key].sent / 1024)} KiB`,
    most(runs(r, (l) => !l.rate && !l.whileChanging)),
    ...(changing ? [most(runs(r, (l) => l.whileChanging))] : []),
    ...plan.rates.map((rate) => {
      const list = runs(r, (l) => l.rate === rate);
      const done = list.filter((l) => !l.tooMany);
      if (!done.length) return list.length ? "too many" : "";
      return `${["p50", "p95", "p99"].map((p) => spread(done.map((l) => l[p]))).join(", ")}${failed(done)}${done.length < list.length ? `, too many in ${list.length - done.length} of ${list.length} rounds` : ""}`;
    }),
  ]));
}

const seen = all.filter((r) => r.rounds.some((round) => round.browser));
if (seen.length) {
  const kib = (list) => spread(list.map((n) => n && n / 1024), " KiB");
  const of = (r, what) => r.rounds.map((round) => round.browser?.[what]).filter(Boolean);
  // Older results do not say it.
  const browsers = [...new Set(seen.flatMap((r) => of(r, "chromium")))];
  console.log(`### In a browser${browsers.length ? ` (Chromium ${browsers.join(" and ")})` : ""}\n`);
  table(["", "A post, all files", "requests", "asks other hosts"], seen.filter((r) => of(r, "website post").length).map((r) => {
    const pages = of(r, "website post");
    return [r.system, kib(pages.map((p) => p.bytes)), spread(pages.map((p) => p.requests)), [...new Set(pages.flatMap((p) => p.elsewhere))].join(", ") || "none"];
  }));
  table(["", "Screen to change a post, first time", "again", "Loaded the first time", "requests", "Loaded again"], seen.filter((r) => of(r, "admin").length).map((r) => {
    const screens = of(r, "admin");
    return [r.system, spread(screens.map((s) => s.firstMs), " ms"), spread(screens.map((s) => s.againMs), " ms"), kib(screens.map((s) => s.bytes)), spread(screens.map((s) => s.requests)), kib(screens.map((s) => s.again?.bytes))];
  }));
}
const busy = all.flatMap((r) => r.rounds.map((round) => round.idle.computerBusyPercent));
console.log(`Other work on the computer while nobody was there: ${spread(busy, " %")} of all its cores.`);
