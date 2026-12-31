// The pages /benchmarks and /changelog: what they take from files, and what they show with and without it.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { LANGUAGES } from '../src/page.mjs';
import { PAGES } from '../src/pages/index.mjs';
import benchmarks from '../src/pages/benchmarks.mjs';
import changelog, { main, released } from '../src/pages/changelog.mjs';
import { page } from '../src/shared.mjs';
import { row } from '../scripts/compare.mjs';

const site = JSON.parse(readFileSync(new URL('../data/site.json', import.meta.url), 'utf8'));
const comparison = JSON.parse(readFileSync(new URL('../data/comparison.json', import.meta.url), 'utf8'));
const draw = (one, t) => page(one, { t, site, comparison, speed: { place: null, systems: [] }, pages: PAGES, hash: (name) => name, style: '', wordmark: '' });

test('the benchmarks show Gesso next to WordPress, and every system of the run', () => {
  for (const t of LANGUAGES) {
    const w = benchmarks.words[t.lang], html = draw(benchmarks, t);
    assert.equal(html.split('<table>').length, 3, t.lang);
    assert.equal(w.beside.length, 6, t.lang);
    assert.equal(html.split('<strong>').length - 1, 6, `${t.lang}: one best number in each row`);
    // Each system has a row in the second table, and others are ahead somewhere.
    assert.equal(html.split('id="others-table"')[1].split('</table>')[0].split('<tr>').length - 2, comparison.systems.length, t.lang);
    assert.ok(html.includes(w.nginx[0]) && html.includes('/pull/106"'), t.lang);
    assert.doesNotMatch(html, /undefined|NaN|null|\[object/, t.lang);
  }
  const english = draw(benchmarks, LANGUAGES[0]);
  assert.match(english, /<td><strong>14 MB<\/strong><\/td><td>513 MB<\/td><td>466 MB<\/td>/);
  assert.match(english, /<td>111,000<\/td><td>110<\/td><td><strong>at least 135,000<\/strong><\/td>/);
  assert.match(draw(benchmarks, LANGUAGES[1]), /111\.000/);
});

test('the numbers are those of the run that docs/benchmarks shows', () => {
  for (const one of comparison.systems) {
    const file = new URL(`../../docs/benchmarks/${comparison.date}/${one.system}.json`, import.meta.url);
    assert.deepEqual(row(one.system, JSON.parse(readFileSync(file, 'utf8'))), one);
  }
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
