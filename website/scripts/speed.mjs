#!/usr/bin/env node
// Fills the speed table of the website from the results of bench/:
//
//   node website/scripts/speed.mjs [folder with the results, otherwise bench/results]
//
// The rules of bench/README.md hold here too: full runs in containers on one machine, and all
// systems or none. If one is missing, nothing is written.
import { readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { SYSTEMS } from '../src/page.mjs';

/** What the table needs of the results, each named after its folder in bench/systems. */
export function table(results) {
  const full = results.filter(({ result }) => !result.quick && result.containers);
  const missing = SYSTEMS.map(([id]) => id).filter((id) => !full.some((one) => one.id === id));
  if (missing.length) throw new Error(`No full run in containers of: ${missing.join(', ')}. All systems or none.`);
  const measured = SYSTEMS.map(([id]) => full.find((one) => one.id === id));
  const places = new Set(measured.map(({ result: { machine, place, posts } }) => JSON.stringify([machine, place?.docker, posts])));
  if (places.size > 1) throw new Error('These results come from different machines or different content and cannot stand in one table.');
  const { machine, posts } = measured[0].result;
  const days = measured.map(({ result }) => result.date.slice(0, 10)).sort();
  return {
    place: {
      machine: `${machine.cpu}, ${machine.cores} cores, ${machine.memoryGiB} GB of memory`,
      date: days[0] === days.at(-1) ? days[0] : `${days[0]} to ${days.at(-1)}`,
      posts,
    },
    systems: measured.map(({ id, result }) => ({
      system: id,
      version: result.version === 'this checkout' ? result.commit.slice(0, 8) : result.version,
      changeMs: result.editMs?.median ?? null,
      memoryMB: Math.round(result.idle.memoryMiB * 10.48576) / 10,
    })),
  };
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const folder = process.argv[2] ?? fileURLToPath(new URL('../../bench/results/', import.meta.url));
  try {
    const results = readdirSync(folder).filter((name) => name.endsWith('.json'))
      .map((name) => ({ id: name.slice(0, -5), result: JSON.parse(readFileSync(join(folder, name), 'utf8')) }));
    writeFileSync(new URL('../data/speed.json', import.meta.url), JSON.stringify(table(results), null, 2) + '\n');
    console.log('data/speed.json is filled. Look at the page before you publish it.');
  } catch (error) {
    console.error(error.code === 'ENOENT' ? `There are no results in ${folder} yet.` : error.message);
    process.exit(1);
  }
}
