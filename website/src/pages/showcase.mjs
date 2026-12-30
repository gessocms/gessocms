import { readFileSync } from 'node:fs';
import { broad, docs, link, linked, opening, part, rows } from '../shared.mjs';
import words from '../words/pages/showcase.mjs';

const read = (path) => JSON.parse(readFileSync(new URL(`../../${path}`, import.meta.url), 'utf8'));
/** Websites that people sent in: `{ id, title, url, about: { en, "pt-BR", es } }`, with a picture `pictures/site-<id>.webp`. The README says how. */
const SITES = read('data/showcase.json');

/** Only once there is one. They stand before the examples, and are never mixed with them. */
const sent = ({ t, w, picture, sites }) => sites.length ? broad({ id: 'sites', ...w.sent }, `<ul class="sites">
      ${sites.map(({ id, title, url, about }) => `<li><a href="${url}">${picture(`site-${id}`, w.sentAlt(title), { plain: true, sizes: '(min-width: 1240px) 362px, (min-width: 992px) 30vw, (min-width: 520px) 45vw, 92vw' })}<strong>${title}</strong><span>${about[t.lang]}</span></a></li>`).join('\n      ')}
    </ul>`) : '';

const example = ({ t, w, picture }) => ({ id, title }) => {
  const to = `/examples/${id}/`, [shows, pages, starter] = w.shows[id];
  return `<li>
        <a href="${to}">${picture(`example-${id}`, t.kinds[id][1], { plain: true, sizes: '(min-width: 1240px) 460px, (min-width: 861px) 38vw, 92vw' })}</a>
        <div>
          <p class="kind">${w.kind}: ${t.kinds[id][0]}</p>
          <h3>${title}</h3>
          <p>${shows}</p>
          ${rows([[w.pages, pages], [w.starter, starter]])}
          ${link(to, w.open(title), ' class="more"')}
        </div>
      </li>`;
};

export default {
  id: 'showcase', words,
  main: ({ sites = SITES, ...d }) => {
    const { site, w, examples } = d;
    return `${opening(w)}
  ${sent({ ...d, sites })}
  ${broad({ id: 'examples', ...w.examples }, `<ul class="shown">
      ${examples.map(example(d)).join('\n      ')}
    </ul>
    <p class="note">${linked(w.begin, `${docs(site, 'run/first-site')}#the-starting-points`)}</p>`)}
  ${part({ id: 'yours', ...w.yours, more: [`${site.repo}/issues/new/choose`, w.send] }, rows(w.asked))}`;
  },
};
