#!/usr/bin/env node
// Print results as Markdown: the median of all rounds, and in brackets the
// least and the most. It sorts by name and names no winner.
//
//   node report.mjs [folder]         the last run, if none is named
import { existsSync, readFileSync, readdirSync, statSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";

const { positionals: [given] } = parseArgs({ allowPositionals: true, options: { quick: { type: "boolean" }, "only-browser": { type: "boolean" }, "only-rest": { type: "boolean" } } });
const results = fileURLToPath(new URL("results/", import.meta.url));
const last = () => {
  const runs = existsSync(results) ? readdirSync(results).filter((name) => statSync(results + name).isDirectory()).sort() : [];
  if (!runs.length) {
    console.error("No run yet.");
    process.exit(1);
  }
  return results + runs.at(-1);
};
const folder = `${given ?? last()}/`;
const files = readdirSync(folder).filter((name) => name.endsWith(".json")).map((name) => JSON.parse(readFileSync(folder + name, "utf8")));
const saves = files.find((r) => r.kind === "save-speed");
const every = files.filter((r) => r.system).sort((a, b) => a.system.localeCompare(b.system));
const measured = every.filter((r) => r.rounds.length);
if (!measured.length) {
  console.error("No system got through a round.");
  process.exit(1);
}
if (new Set(measured.map((r) => JSON.stringify([r.machine, r.place.docker, r.place.engine]))).size > 1) {
  console.error("These results come from different machines and cannot stand in one table.");
  process.exit(1);
}

const digits = (n) => (n >= 100 ? 0 : n >= 10 ? 1 : 2);
const short = (n) => (n >= 1000 ? Math.round(n).toLocaleString("en-US") : String(Number(n.toFixed(digits(n)))));
/** "median (least–most)", or only one number when they are the same. */
const spread = (list, unit = "") => {
  const sorted = list.filter((n) => Number.isFinite(n)).toSorted((a, b) => a - b);
  if (!sorted.length) return "";
  const middle = sorted.length % 2 ? sorted[(sorted.length - 1) / 2] : (sorted[sorted.length / 2 - 1] + sorted[sorted.length / 2]) / 2;
  const [low, high] = [short(sorted[0]), short(sorted.at(-1))];
  return `${short(middle)}${unit}${low === high ? "" : ` (${low}–${high})`}`;
};
const lines = (text = "") => console.log(text);
/** Without the columns that nobody has a number for, and without rows that are empty. */
const table = (head, rows, align = "---:") => {
  const filled = rows.filter((row) => row.slice(1).some((cell) => cell !== ""));
  if (!filled.length) return false;
  const columns = head.map((_, i) => i).filter((i) => i === 0 || filled.some((row) => row[i] !== ""));
  const print = (row) => lines(`| ${columns.map((i) => row[i]).join(" | ")} |`);
  print(head);
  print(head.map((_, i) => (i ? align : "---")));
  filled.forEach(print);
  lines();
  return true;
};

const { machine, place } = measured[0];
const days = [...new Set(measured.flatMap((r) => r.rounds.map((round) => round.date.slice(0, 10))))].sort();
if (every.some((r) => r.quick)) lines("**A trial of the setups. These numbers are not results.**\n");
if (every.some((r) => !r.containers)) lines("**Without containers: do not compare these numbers with others.**\n");
lines(`${machine.cpu}, ${machine.cores} cores, ${machine.memoryGiB} GiB, ${machine.system}.${place.docker ? ` Docker ${place.docker}: ${place.engine}.` : ""} ${days.join(" and ")}.`);
lines(`The scripts are those of commit ${[...new Set(every.map((r) => r.commit))].join(" and ")}. The median of all rounds, and in brackets the least and the most.\n`);
const one = [...new Map(every.map((r) => [r.system, r])).values()];
table(["System", "Version", "Setup"], one.map((r) => [r.system, r.version === "this checkout" ? `commit ${r.program?.commit ?? r.commit}${r.program ? `, SHA-256 ${r.program.sha256}` : ""}` : r.version, r.setup]), "---");
if (one.some((r) => r.settings?.length)) {
  lines("Settings that are not those a system comes with, or that matter here:\n");
  for (const r of one) if (r.settings?.length) lines(`- **${r.system}:** ${r.settings.join("; ")}.`);
  lines();
}

for (const count of [...new Set(every.map((r) => r.posts))].sort((a, b) => a - b)) size(count, every.filter((r) => r.posts === count));

function size(count, some) {
  const all = some.filter((r) => r.rounds.length);
  lines(`## ${count.toLocaleString("en-US")} posts\n`);
  lines(`Rounds: ${all.map((r) => `${r.system} ${r.rounds.length}`).join(", ") || "none"}.\n`);
  const troubles = some.flatMap((r) => [
    ...(r.failed ? [`${r.system} did not get through the setup: ${r.failed}`] : []),
    ...(r.troubles ?? []).map((t) => `${r.system}, round ${t.round}: ${t.error}`),
    ...r.rounds.flatMap((round) => Object.entries(round.failed ?? {}).map(([what, error]) => `${r.system}, round ${round.order}, ${what}: ${error}`)),
  ]);
  if (troubles.length) lines(`What failed, and has no number below for that reason:\n\n${troubles.map((t) => `- ${t.replace(/\s+/g, " ")}`).join("\n")}\n`);
  if (!all.length) return;
  const { plan, line } = all[0];

  const of = (r, what) => r.rounds.flatMap(what);
  /** Who is not in a table, and why. That is no slow answer. */
  const missing = (kind, there) => {
    const out = all.filter((r) => !there(r)).map((r) => `${r.system}${r.cannot?.[kind] ? ` (${r.cannot[kind]})` : " (not measured)"}`);
    if (out.length) lines(`Not in this table: ${out.join(", ")}.\n`);
  };

  if (plan.starts) {
    lines("### At rest, and starting\n");
    table(["", "Memory, nobody there", "Memory after the load", "Processor, nobody there", "Start", "Filled in"], all.map((r) => [r.system,
      spread(of(r, (x) => x.idle?.memoryMiB), " MiB"), spread(of(r, (x) => x.afterLoadMiB), " MiB"), spread(of(r, (x) => x.idle?.cpuPercentOfOneCore), " %"),
      spread(of(r, (x) => x.startMs), " ms"), r.fillSeconds ? `${r.fillSeconds} s` : ""]));
    const several = all.filter((r) => Object.keys(r.rounds[0].idle?.parts ?? {}).length > 1);
    if (several.length) lines("### Each container at rest\n");
    table(["", "Container", "Memory", "Processor"], several.flatMap((r) => Object.keys(r.rounds[0].idle.parts).map((name) =>
      [r.system, name, spread(of(r, (x) => x.idle.parts[name]?.memoryMiB), " MiB"), spread(of(r, (x) => x.idle.parts[name]?.cpuPercentOfOneCore), " %")])));
  }

  for (const [kind, where] of [["website", "on the website"], ["api", "in the content API"]]) {
    const has = (r) => of(r, (x) => x.editMs?.[kind] ?? []).length + of(r, (x) => x.newMs?.[kind] ?? []).length > 0;
    if (!all.some(has)) continue;
    lines(`### A new post, and a change, ${where}\n`);
    lines("From sending it to the system until a visitor gets it. \"Answer\" is when the system said that it is done.\n");
    const news = (r, what) => spread(of(r, (x) => (x.newMs?.[kind] ?? []).map((n) => n[what])), " ms");
    table(["", "New post: at its address", "and in the list", "answer", "New title: at its address", "answer"], all.filter(has).map((r) => [r.system,
      news(r, "page"), news(r, "list"), news(r, "answer"), spread(of(r, (x) => x.editMs?.[kind] ?? []), " ms"), spread(of(r, (x) => x.editAnswerMs?.[kind] ?? []), " ms")]));
    missing(kind, has);
  }

  for (const [title, key] of [["A post on the website", "website post"], ["The list on the website", "website list"], ["A post from the content API", "api post"], ["The list from the content API", "api list"]]) {
    const has = (r) => r.pages[key] && plan.seconds;
    if (!all.some(has)) continue;
    const runs = (r, which) => of(r, (round) => (round.load[key] ?? []).filter(which));
    const failed = (list) => {
      const [bad, sent] = [list.reduce((n, l) => n + l.failed, 0), list.reduce((n, l) => n + l.sent, 0)];
      return bad ? `, ${bad} of ${sent} failed` : "";
    };
    const most = (list) => (list.length ? `${list.some((l) => l.generatorBusy > 0.8) ? "at least " : ""}${spread(list.map((l) => l.perSecond))}${failed(list)}` : "");
    lines(`### ${title}\n`);
    table(["", "Size, sent", "Answers per second at most", "while a title changes every second", ...plan.rates.map((rate) => `${rate.toLocaleString("en-US")} per second: median, 95 %, 99 % (ms)`)], all.filter(has).map((r) => [
      r.system,
      `${short(r.pages[key].bytes / 1024)} KiB, ${short(r.pages[key].sent / 1024)} KiB`,
      most(runs(r, (l) => !l.rate && !l.whileChanging)),
      most(runs(r, (l) => l.whileChanging)),
      ...plan.rates.map((rate) => {
        const list = runs(r, (l) => l.rate === rate);
        const done = list.filter((l) => !l.tooMany);
        if (!done.length) return list.length ? "too many" : "";
        return `${["p50", "p95", "p99"].map((p) => spread(done.map((l) => l[p]))).join(", ")}${failed(done)}${done.length < list.length ? `, too many in ${list.length - done.length} of ${list.length} rounds` : ""}`;
      }),
    ]));
    // Older results have none of this.
    const busy = plan.rates.includes(500) ? 500 : plan.rates[0];
    const cost = (list, what, unit) => spread(list.map((l) => l[what]), unit);
    table(["", "Processor time for 1,000 answers, at most per second", "Memory meanwhile", `Processor at ${busy} per second`, "Memory meanwhile"], all.filter(has).map((r) => {
      const [full, some] = [runs(r, (l) => !l.rate && !l.whileChanging), runs(r, (l) => l.rate === busy && !l.tooMany)];
      return [r.system, cost(full, "cpuMsPerThousand", " ms"), cost(full, "memoryMiB", " MiB"), cost(some, "cpuPercentOfOneCore", " % of a core"), cost(some, "memoryMiB", " MiB")];
    }));
    missing(key.split(" ")[0], has);
  }

  const seen = all.filter((r) => r.rounds.some((round) => round.browser));
  if (seen.length) {
    const kib = (list) => spread(list.map((n) => n && n / 1024), " KiB");
    const looks = (r, what) => r.rounds.map((round) => round.browser?.[what]).filter(Boolean);
    // Older results do not say it.
    const browsers = [...new Set(seen.flatMap((r) => looks(r, "chromium")))];
    lines(`### In a browser${browsers.length ? ` (Chromium ${browsers.join(" and ")})` : ""}\n`);
    table(["", "A post, all files", "requests", "asks other hosts"], seen.filter((r) => looks(r, "website post").length).map((r) => {
      const pages = looks(r, "website post");
      return [r.system, kib(pages.map((p) => p.bytes)), spread(pages.map((p) => p.requests)), [...new Set(pages.flatMap((p) => p.elsewhere))].join(", ") || "none"];
    }));
    const has = (r) => looks(r, "admin").length + looks(r, "adminOverLine").length > 0;
    if (seen.some(has)) {
      lines("The screen to change a post, until its title and text are there to be changed:\n");
      const at = line ? `${line.roundTripMs} ms and ${line.mbitPerSecond} Mbit/s` : "";
      table(["", `Over ${at}: first time`, "again", "On the same computer: first time", "again", "Loaded the first time", "requests", "Loaded again"], seen.filter(has).map((r) => {
        const [near, far] = [looks(r, "admin"), looks(r, "adminOverLine")];
        return [r.system, spread(far.map((s) => s.firstMs), " ms"), spread(far.map((s) => s.againMs), " ms"), spread(near.map((s) => s.firstMs), " ms"), spread(near.map((s) => s.againMs), " ms"),
          kib(near.map((s) => s.bytes)), spread(near.map((s) => s.requests)), kib(near.map((s) => s.again?.bytes))];
      }));
      missing("admin", has);
    }
  }
  const busy = all.flatMap((r) => r.rounds.map((round) => round.idle?.computerBusyPercent));
  lines(`Other work on the computer while nobody was there: ${spread(busy, " %")} of all its cores.\n`);
}

if (saves) {
  lines("## What a save costs Gesso\n");
  lines(`\`scripts/save-speed.py\` in a container with the same limits, ${saves.system}, ${saves.date.slice(0, 10)}. Every save is on the drive before the answer comes.\n`);
  const rounds = Object.values(saves.rounds)[0];
  table(["", `Median of ${rounds.length} rounds`], Object.keys(rounds[0]).map((name) => [name, spread(rounds.map((round) => round[name]), " ms")]));
}
