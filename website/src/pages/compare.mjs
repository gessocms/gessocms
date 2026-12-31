// The one structure of all pages below /compare. A page is a file of words, src/words/pages/compare-<name>.mjs, and one line that hands them over.
import { address, broad, docs, link, linked, next, opening, part, rows } from '../shared.mjs';
import shared, { GESSO, ROWS } from '../words/pages/compare.mjs';

/** The day the facts were read, as people write it in this language. */
const day = (t, date) => new Date(date).toLocaleDateString(t.lang === 'en' ? 'en-GB' : t.lang, { dateStyle: 'long', timeZone: 'UTC' });

/** What stands in a cell, with [its words] leading to where that is written. A statement without a source is a mistake, and so is a source that nobody can open. */
function said(text, href, where) {
  if (!href || !/\[.+?\]/.test(text)) throw new Error(`${where} needs [words] that lead to its source`);
  // An amount stays on one line with its currency.
  return linked(text.replaceAll('US$ ', () => 'US$&nbsp;'), href);
}

const list = (id, headline, items) => `<div><h2 id="${id}">${headline}</h2><ul aria-labelledby="${id}">${items.map((one) => `<li>${one}</li>`).join('')}</ul></div>`;

/** A table that becomes one block for each row on a phone. The roles stay, as some browsers forget them when a table is no longer drawn as one. */
const table = (caption, names, lines) => `<table class="side" role="table">
      <caption id="side">${caption}</caption>
      <thead role="rowgroup"><tr role="row"><td role="cell"></td>${names.map((name) => `<th scope="col" role="columnheader">${name}</th>`).join('')}</tr></thead>
      <tbody role="rowgroup">
        ${lines.map(([name, ...cells]) => `<tr role="row"><th scope="row" role="rowheader">${name}</th>${cells.map((cell, i) => `<td role="cell"><b aria-hidden="true">${names[i]}</b>${cell}</td>`).join('')}</tr>`).join('\n        ')}
      </tbody>
      </table>`;

/** `words` and `facts` are those of one other product. What it has no row for was not found on its own pages, and is left out. */
export default (id, words, facts) => ({
  id,
  words: Object.fromEntries(Object.entries(words).map(([lang, own]) => [lang, { ...own, shared: shared[lang] }])),
  main: ({ site, t, w }) => {
    const s = w.shared, checked = day(t, facts.checked);
    // The price is the one of the plans, so that it is written down only once.
    const ours = (key) => said(s.gesso[key].replace('PRICE', () => t.plans[1][1]), key === 'license' ? `${site.repo}/blob/main/LICENSE` : key === 'cost' ? address(t, 'pricing') : docs(site, GESSO[key]), `Gesso: ${key}`);
    return `${opening({ headline: w.headline, lead: w.lead, note: s.by(checked), there: '#checked' })}
  <section class="wrap choose">
    ${list('choose-gesso', s.chooseGesso, w.chooseGesso)}
    ${list('choose-other', s.chooseOther(w.name), w.chooseOther)}
  </section>
  ${broad({ id: 'table', headline: s.table, lead: s.tableLead }, `${table(s.caption(w.name), ['Gesso', w.name], ROWS.filter((key) => w.rows[key]).map((key) => [s.rows[key], ours(key), said(w.rows[key], facts.rows[key], `${w.name}: ${key}`)]))}
    <p class="note">${linked(s.speed, address(t, 'benchmarks'))}</p>`)}
  ${part({ id: 'moving', headline: w.moving.headline, lead: w.moving.lead, more: [docs(site, facts.guide), w.moving.more] }, rows([
    ...w.moving.rows,
    [s.back[0], linked(s.back[1], docs(site, 'run/import'))],
  ]))}
  ${part({ id: 'checked', headline: s.checked(checked), lead: `${s.checkedLead(w.name)} ${w.about}` }, `${rows([
    [s.official, facts.official.map((href, i) => link(href, w.official[i])).join('<br>')],
    [s.wrong, linked(s.tell, `${site.repo}/issues/new/choose`)],
  ])}
      <p class="note">${s.names}</p>`)}
  ${next({ headline: s.next, lead: s.nextLead, buttons: [[address(t, 'playground'), t.tryHere], [`${t.path}#install`, site.install ? t.installGesso : t.build]] })}`;
  },
});
