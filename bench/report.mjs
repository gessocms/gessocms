#!/usr/bin/env node
// Print the results in results/ as Markdown. It sorts by name and names no
// winner.
import { readdirSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const folder = fileURLToPath(new URL("results/", import.meta.url));
const all = readdirSync(folder)
  .filter((name) => name.endsWith(".json"))
  .map((name) => JSON.parse(readFileSync(folder + name, "utf8")))
  .filter((r) => !r.quick && r.containers)
  .sort((a, b) => a.system.localeCompare(b.system));
if (!all.length) {
  console.error("No full run in containers yet. Quick runs and runs without containers are left out.");
  process.exit(1);
}
const machines = new Set(all.map((r) => JSON.stringify([r.machine, r.place.docker])));
if (machines.size > 1) {
  console.error("These results come from different machines and cannot stand in one table.");
  process.exit(1);
}

const table = (head, rows) => {
  if (!rows.length) return;
  console.log(`| ${head.join(" | ")} |\n| ${head.map((_, i) => (i ? "---:" : "---")).join(" | ")} |`);
  for (const row of rows) console.log(`| ${row.join(" | ")} |`);
  console.log();
};
const rate = (run) => (run.failed ? `${run.p50} / ${run.p99} (${run.failed} of ${run.sent} failed)` : `${run.p50} / ${run.p99}`);
const most = (run) => `${run.generatorBusy > 0.8 ? "more than " : ""}${run.perSecond}${run.failed ? ` (${run.failed} failed)` : ""}`;

const { machine, place } = all[0];
console.log(`${machine.cpu}, ${machine.cores} cores, ${machine.memoryGiB} GiB, ${machine.system}, Docker ${place.docker}. ${all[0].posts} posts.\n`);
table(["System", "Version", "Setup", "Date"], all.map((r) => [r.system, r.version === "this checkout" ? r.commit : r.version, r.setup, r.date.slice(0, 10)]));
table(["", "Memory, nobody there", "after the load", "Processor, nobody there", "Start", "A change is on the website after", "in the API after"], all.map((r) => [
  r.system, `${r.idle.memoryMiB} MiB`, `${r.afterLoad.memoryMiB} MiB`, `${r.idle.cpuPercentOfOneCore} %`, `${r.startMs.median} ms`,
  ...["website", "api"].map((kind) => (r.editMs?.[kind] ? `${r.editMs[kind].median} ms` : r.load[`${kind} post`] ? "not measured" : "")),
]));
for (const [title, key] of [["A post on the website", "website post"], ["The list on the website", "website list"], ["A post from the API", "api post"], ["The list from the API", "api list"]]) {
  const with_ = all.filter((r) => r.load[key]);
  if (!with_.length) continue;
  console.log(`### ${title}\n`);
  table(["", "Size, sent", ...with_[0].load[key].filter((l) => l.rate).map((l) => `${l.rate} per second: median / 99 % in ms`), "Most per second"], with_.map((r) => [
    r.system,
    `${(r.pages[key].bytes / 1024).toFixed(1)} KiB, ${(r.pages[key].sent / 1024).toFixed(1)} KiB`,
    ...r.load[key].filter((l) => l.rate).map(rate),
    most(r.load[key].find((l) => !l.rate)),
  ]));
}
