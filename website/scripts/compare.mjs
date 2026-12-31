#!/usr/bin/env node
// Fills the tables of /benchmarks from the files of one run of bench/:
//
//   node website/scripts/compare.mjs docs/benchmarks/2026-12-31
//
// All systems of the run, and of each the median of its rounds. What a system does not have,
// or what was not measured, is null, and the page shows a dash.
import { readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { MORE, SYSTEMS } from '../src/page.mjs';

const ALL = [...SYSTEMS, ...MORE];

const middle = (values) => {
  const all = values.filter((value) => Number.isFinite(value)).sort((a, b) => a - b), half = all.length >> 1;
  if (!all.length) return null;
  return all.length % 2 ? all[half] : (all[half - 1] + all[half]) / 2;
};
const MB = 1.048576;

/** What the tables say about one system. */
export function row(id, { rounds, posts }) {
  const of = (value) => middle(rounds.flatMap((round) => value(round) ?? []));
  // The run without a limit, and without changes meanwhile.
  const most = (kind) => rounds.flatMap(({ load }) => (load?.[kind] ?? []).filter(({ rate, whileChanging }) => rate === null && !whileChanging));
  const website = most('website post'), rest = of(({ idle }) => idle?.memoryMiB);
  return {
    system: id, posts,
    memoryMB: rest && Math.round(rest * MB),
    startMs: of(({ startMs }) => middle(startMs ?? [])),
    websitePerSecond: middle(website.map(({ perSecond }) => perSecond)),
    // The program that asks was close to its own limit, so the server could do more.
    atLeast: website.some(({ generatorBusy }) => generatorBusy > 0.8),
    apiPerSecond: middle(most('api post').map(({ perSecond }) => perSecond)),
    websiteChangeMs: of(({ editMs }) => editMs?.website),
    apiChangeMs: of(({ editMs }) => editMs?.api),
    // All that a browser loads for one post.
    postBytes: of(({ browser }) => browser?.['website post']?.bytes),
  };
}

if (import.meta.main) {
  const folder = resolve(process.argv[2] ?? '');
  const found = Object.fromEntries(readdirSync(folder).filter((file) => file.endsWith('.json')).map((file) => [file.slice(0, -5), JSON.parse(readFileSync(join(folder, file), 'utf8'))]).filter(([, { kind }]) => kind !== 'save-speed'));
  const unknown = Object.keys(found).filter((id) => !ALL.some(([one]) => one === id));
  if (unknown.length) throw new Error(`Not in SYSTEMS of src/page.mjs: ${unknown.join(', ')}. All systems of a run, or none.`);
  for (const id of ['gesso', 'wordpress', 'wordpress-cache']) if (!found[id]) throw new Error(`No ${id}.json in ${folder}.`);
  const systems = ALL.filter(([id]) => found[id]).map(([id]) => row(id, found[id]));
  const date = Object.values(found).flatMap(({ rounds }) => rounds.map((round) => round.date.slice(0, 10))).sort()[0];
  writeFileSync(new URL('../data/comparison.json', import.meta.url), JSON.stringify({ date, posts: found.gesso.posts, cpu: found.gesso.machine.cpu, systems }, null, 2) + '\n');
}
