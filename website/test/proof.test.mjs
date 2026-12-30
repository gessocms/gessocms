// The pages /benchmarks, /changelog and /roadmap: what they take from files, and what they show with and without it.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { LANGUAGES, SYSTEMS } from '../src/page.mjs';
import { PAGES } from '../src/pages/index.mjs';
import benchmarks, { WORK } from '../src/pages/benchmarks.mjs';
import changelog, { main, released } from '../src/pages/changelog.mjs';
import roadmap from '../src/pages/roadmap.mjs';
import { page } from '../src/shared.mjs';

const site = JSON.parse(readFileSync(new URL('../data/site.json', import.meta.url), 'utf8'));
const nothing = { place: null, systems: [] };
const measured = {
  place: { machine: 'A processor, 4 cores, 8 GB of memory', date: '2027-01-02', posts: 500 },
  systems: SYSTEMS.map(([system]) => ({ system, version: '1.2', websiteMs: 1234, apiMs: 30, memoryMB: 7.3 })),
};
const draw = (one, t, speed = nothing) => page(one, { t, site, speed, pages: PAGES, hash: (name) => name, style: '', wordmark: '' });

test('the benchmarks are whole without the comparison, and have its tables with it', () => {
  for (const t of LANGUAGES) {
    const w = benchmarks.words[t.lang], without = draw(benchmarks, t), full = draw(benchmarks, t, measured);
    assert.equal(w.work.length, WORK.length, t.lang);
    assert.ok(!without.includes('id="speed"') && !without.includes(t.check), t.lang);
    assert.equal(without.split('<table>').length, 2, t.lang);
    assert.equal(full.split('<table>').length, 4, t.lang);
    // Others are ahead in one thing, and that stands there either way.
    for (const html of [without, full]) {
      assert.ok(html.includes(w.nginx[0]) && html.includes('/pull/106"'), t.lang);
      assert.doesNotMatch(html, /undefined|NaN|\[object/, t.lang);
    }
  }
  assert.match(draw(benchmarks, LANGUAGES[1]), /<td>1\.013 ms<\/td>/);
});

test('the changelog shows what was released, the newest first, and nothing else', () => {
  const file = '# Changelog\n\n## [Unreleased]\n\n### Added\n\n## [0.2.0] - 2027-02-03\n\n## [0.2.0-rc.1] - 2027-02-01\n\n## [0.1.0] - 2026-12-30\n\n[0.1.0]: https://example.com\n';
  assert.deepEqual(released(file), [['0.2.0', '2027-02-03'], ['0.1.0', '2026-12-30']]);
  for (const t of LANGUAGES) {
    const w = changelog.words[t.lang], html = main({ site, t, w }, released(file));
    // The day is the one of the file, and a version without words leads to its part of it.
    assert.ok(html.indexOf('Gesso 0.2.0') < html.indexOf('Gesso 0.1.0') && html.includes(`<p>${w.short}</p>`), t.lang);
    assert.ok(html.includes('datetime="2026-12-30"') && html.includes('CHANGELOG.md#020---2027-02-03"'), t.lang);
    assert.doesNotMatch(html, /Unreleased|rc\.1|undefined|Invalid/, t.lang);
  }
  assert.match(main({ site, t: LANGUAGES[0], w: changelog.words.en }, released(file)), />30 December 2026<\/time>/);
});

test('the words of a version are of one that is in the changelog', () => {
  const known = released(readFileSync(new URL('../../CHANGELOG.md', import.meta.url), 'utf8')).map(([version]) => version);
  for (const version of Object.keys(changelog.words.en.versions)) assert.ok(known.includes(version), version);
});

test('the roadmap stops naming the comparison once it is there', () => {
  for (const t of LANGUAGES) {
    const [name] = roadmap.words[t.lang].others;
    assert.ok(draw(roadmap, t).includes(name) && !draw(roadmap, t, measured).includes(name), t.lang);
  }
});
