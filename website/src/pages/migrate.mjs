import { address, docs, keep, linked, next, opening, part, row, rows } from '../shared.mjs';
import words from '../words/pages/migrate.mjs';

/** Where the guides are in the docs. `import` is the one for everything that has no page of its own. */
const GUIDES = [
  ['wordpress', 'ghost', 'squarespace', 'import'],
  ['import', 'import', 'import', 'import', 'wix'],
  ['drupal', 'contentful', 'sanity', 'strapi', 'directus', 'payload'],
];

/** One system in a row: its name, what comes along, what stays behind, and its guide. */
const from = ({ site, w }) => `<section class="wrap" id="from">
    <div class="beside">
      <h2>${keep(w.from)}</h2>
      <div><p>${w.fromLead}</p></div>
    </div>
    ${w.groups.map(([name, lead, list], g) => `<div class="from">
      <div class="head"><h3>${name}</h3><p>${lead}</p></div>
      <ul>${list.map(([system, comes, stays], i) => `
        <li><h4>${system}</h4><dl><div><dt>${w.comes}</dt><dd>${comes}</dd></div><div><dt>${w.stays}</dt><dd>${stays}</dd></div></dl><a href="${docs(site, `run/${GUIDES[g][i]}`)}">${w.guide}<span class="unseen">: ${system}</span></a></li>`).join('')}
      </ul>
    </div>`).join('\n    ')}
    <p class="note">${linked(w.many, `${docs(site, 'run/import')}#many-locations`)}</p>
  </section>`;

export default {
  id: 'migrate', words,
  main: (d) => {
    const { site, t, w } = d, how = docs(site, 'run/import');
    return [
      opening({ ...w, buttons: [['#from', w.find], [how, w.how]] }),
      part({ id: 'steps', headline: w.steps, lead: w.stepsLead }, rows(w.stepList.map(([name, text], i) => [`${i + 1}. ${name}`, text]))),
      from(d),
      part({ id: 'behind', headline: w.behind, lead: w.behindLead }, rows(w.behindList)),
      part({ id: 'addresses', headline: w.addresses, lead: w.addressesLead, more: [`${how}#look-at-the-plan`, w.addressesHow] }, rows(w.addressList)),
      part({ id: 'after', headline: w.after, lead: w.afterLead }, rows(w.afterList.map((one, i) => row(one, docs(site, ['run/site-settings', 'run/import', 'write/change-a-text', 'run/forms', 'run/internet'][i]))))),
      next({ headline: w.end, lead: w.endLead, buttons: [[`${t.path}#install`, site.install ? t.installGesso : t.build], [address(t, 'pricing'), w.prices]] }),
    ].join('\n  ');
  },
};
