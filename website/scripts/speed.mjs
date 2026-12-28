#!/usr/bin/env node
// Fills the speed table of the website from the results of bench/:
//
//   node website/scripts/speed.mjs [folder of a run, otherwise the last one in bench/results]
//
// It takes the results with 500 posts, as the page says that number.
//
// The rules of bench/README.md hold here too: full runs in containers on one machine, and all
// systems or none. The number in a table is the median of all rounds. If one is missing, nothing is written.
import { readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { SYSTEMS } from '../src/page.mjs';

/** A number above 0 as it is in the file. Anything else is a broken measurement, and says where it is. */
function measured(id, result, path) {
  const value = path.split('.').reduce((at, key) => at?.[key], result);
  if (!(Number.isFinite(value) && value > 0)) throw new Error(`${id}.json: ${path} is ${JSON.stringify(value) ?? 'missing'}, not a number above 0.`);
  return value;
}

/** The middle one of what all rounds measured. A round without it is a broken measurement too. */
function middle(id, { rounds, plan }, name, of) {
  if (!rounds?.length || rounds.length !== plan?.rounds) throw new Error(`${id}.json: ${rounds?.length ?? 0} of ${plan?.rounds ?? 'unknown'} rounds. Measure it again.`);
  const values = rounds.flatMap((round, at) => {
    const found = [of(round) ?? []].flat(), wrong = found.find((value) => !(Number.isFinite(value) && value > 0));
    if (!found.length || wrong !== undefined) throw new Error(`${id}.json: ${name} of round ${at + 1} is ${found.length ? JSON.stringify(wrong) : 'missing'}, not a number above 0.`);
    return found;
  }).sort((a, b) => a - b);
  const half = values.length >> 1;
  return values.length % 2 ? values[half] : (values[half - 1] + values[half]) / 2;
}

function version(id, { version, commit: scripts, program }) {
  // A program that was built before is of its own commit, and the scripts may be newer.
  const commit = program?.commit ?? scripts;
  if (program?.profile?.startsWith('LEAN_BUILD')) throw new Error(`${id}.json: this is not the program that ships. Build it without --lean.`);
  if (version !== 'this checkout') {
    if (typeof version !== 'string' || !version) throw new Error(`${id}.json: version is missing.`);
    return version;
  }
  if (!/^[0-9a-f]{40}$/.test(commit)) throw new Error(`${id}.json: commit is ${JSON.stringify(commit) ?? 'missing'}. Measure a commit that everybody can look up, without changes.`);
  return commit.slice(0, 8);
}

/** Longer apart, and it is no longer one run. */
const DAYS = 14;

/** What the tables need of the results, each named after its folder in bench/systems. */
export function table(results, wanted = SYSTEMS) {
  const full = results.filter(({ result }) => !result.quick && result.containers);
  const missing = wanted.map(([id]) => id).filter((id) => !full.some((one) => one.id === id));
  if (missing.length) throw new Error(`No full run in containers of: ${missing.join(', ')}. All systems or none.`);
  const all = wanted.map(([id, , api]) => ({ ...full.find((one) => one.id === id), api }));
  const places = new Set(all.map(({ result: { machine, place, posts } }) => JSON.stringify([machine, place?.docker, posts])));
  if (places.size > 1) throw new Error('These results come from different machines or different content and cannot stand in one table.');
  const days = all.flatMap(({ id, result: { rounds = [] } }) => rounds.map(({ date }, at) => {
    if (!date || Number.isNaN(Date.parse(date))) throw new Error(`${id}.json: date of round ${at + 1} is ${JSON.stringify(date) ?? 'missing'}.`);
    return new Date(date).toISOString().slice(0, 10);
  })).sort();
  if (Date.parse(days.at(-1)) - Date.parse(days[0]) > DAYS * 864e5) throw new Error(`These results are from ${days[0]} to ${days.at(-1)}. Measure all systems again within ${DAYS} days.`);
  const [{ id: first, result }] = all;
  if (!result.machine?.cpu) throw new Error(`${first}.json: machine.cpu is missing.`);
  return {
    place: {
      machine: `${result.machine.cpu}, ${measured(first, result, 'machine.cores')} cores, ${measured(first, result, 'machine.memoryGiB')} GB of memory`,
      date: days[0] === days.at(-1) ? days[0] : `${days[0]} to ${days.at(-1)}`,
      posts: measured(first, result, 'posts'),
    },
    systems: all.map(({ id, api, result }) => ({
      system: id,
      version: version(id, result),
      ...(!api && { websiteMs: middle(id, result, 'editMs.website', ({ editMs }) => editMs?.website) }),
      ...((api || id === 'gesso') && { apiMs: middle(id, result, 'editMs.api', ({ editMs }) => editMs?.api) }),
      memoryMB: Math.round(middle(id, result, 'idle.memoryMiB', ({ idle }) => idle?.memoryMiB) * 10.48576) / 10,
    })),
  };
}

const parse = (file) => {
  try {
    return JSON.parse(readFileSync(file, 'utf8'));
  } catch (error) {
    throw new Error(`${file}: ${error.message}`);
  }
};

/** The results with 500 posts in the folder of a run. Files of older runs do not say the number in their name. */
export function read(folder) {
  return readdirSync(folder).map((name) => ({ name, id: /^([a-z-]+?)(-500)?\.json$/.exec(name)?.[1] }))
    .filter(({ id }) => id && id !== 'save-speed')
    .map(({ name, id }) => ({ id, result: parse(join(folder, name)) }));
}

if (import.meta.main) {
  const all = fileURLToPath(new URL('../../bench/results/', import.meta.url));
  let folder = process.argv[2] ?? all;
  try {
    // Named after their time, so the last one is the newest.
    if (!process.argv[2]) folder = join(all, readdirSync(all).filter((name) => /^\d[\d-]+$/.test(name)).sort().at(-1) ?? 'none');
    const results = read(folder);
    writeFileSync(new URL('../data/speed.json', import.meta.url), JSON.stringify(table(results), null, 2) + '\n');
    console.log('data/speed.json is filled. Look at the page before you publish it.');
  } catch (error) {
    console.error(error.code === 'ENOENT' ? `There are no results in ${folder} yet.` : error.message);
    process.exit(1);
  }
}
