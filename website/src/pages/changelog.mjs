import { readFileSync } from 'node:fs';
import { address, docs, next, opening, part, row, rows } from '../shared.mjs';
import words from '../words/pages/changelog.mjs';

/** The released versions in CHANGELOG.md, the newest first, as [number, day]. What is under "Unreleased" is in none yet, and what is only tried (1.0.0-rc.1) is left out too. */
export const released = (text) => [...text.matchAll(/^## \[(\d+\.\d+\.\d+)\] - (\d{4}-\d{2}-\d{2})\s*$/gm)].map(([, version, day]) => [version, day]);

const VERSIONS = released(readFileSync(new URL('../../../CHANGELOG.md', import.meta.url), 'utf8'));
if (!VERSIONS.length) throw new Error('CHANGELOG.md has no version such as "## [0.1.0] - 2026-12-29"');

/** As GitHub names the heading of a version. */
const place = (version, day) => `${version.replaceAll('.', '')}---${day}`;
const day = (t, text) => new Date(text).toLocaleDateString(t.lang === 'en' ? 'en-GB' : t.lang, { dateStyle: 'long', timeZone: 'UTC' });

/** Number and day come from CHANGELOG.md. A version that has no words here yet leads to its part of the file. */
export const main = ({ site, t, w }, versions = VERSIONS) => {
  const file = `${site.repo}/blob/main/CHANGELOG.md`, update = docs(site, 'run/update');
  return `${opening({ ...w, buttons: [[file, w.all], [update, w.update]] })}
  ${versions.map(([version, date]) => part({
    id: `v${version.replaceAll('.', '-')}`, headline: `Gesso ${version}`, lead: `<time datetime="${date}">${day(t, date)}</time>`, more: [`${file}#${place(version, date)}`, w.whole],
  }, w.versions[version] ? rows(w.versions[version].map((one) => row(one, update))) : `<p>${w.short}</p>`)).join('\n  ')}
  ${part({ id: 'numbers', headline: w.numbers, lead: w.numbersLead }, rows([...w.kinds, w.updating, row(w.hear, `${update}#hear-of-a-new-version`)]))}
  ${next({ ...w.end, buttons: [[address(t, 'features'), w.onward], [`${t.path}#install`, site.install ? t.installGesso : t.build]] })}`;
};

export default { id: 'changelog', words, main: (d) => main(d) };
