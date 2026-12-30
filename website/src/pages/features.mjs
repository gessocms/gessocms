import { address, broad, docs, next, opening, part, row, rows } from '../shared.mjs';
import words from '../words/pages/features.mjs';
import { WORK } from './benchmarks.mjs';

/** The parts of the page, in the order of the menu. The names, lines and texts are `parts` in the words. */
export const PARTS = ['fast', 'editing', 'ai', 'design', 'languages', 'forms', 'search', 'review', 'api'];

export default {
  id: 'features', words,
  main: (d) => {
    const { site, t, w, picture } = d, p = w.parts;
    const to = (list, places = []) => rows(list.map((one, i) => row(one, places[i])));
    // The numbers are those of /benchmarks, so that the two pages cannot say different things.
    const time = (i) => { const [, [value, unit]] = WORK[i]; return `${value.toLocaleString(t.number)} ${unit}`; };
    const more = (id, href) => ({ id, headline: p[id].headline, lead: p[id].lead, more: [href, p[id].more] });
    const shown = (name, alt, phone, tablet) => `<figure>${picture(name, alt, { phone, tablet, sizes: '(min-width: 1240px) 1144px, 94vw' })}</figure>`;
    return `${opening({ ...w, buttons: [[address(t, 'playground'), t.tryHere], [`${t.path}#install`, site.install ? t.installGesso : t.build]] })}
  ${part({ ...more('fast', address(t, 'benchmarks')), dark: true }, rows(p.fast.rows.map(([name, text]) => [name, typeof text === 'string' ? text : text(time(0), time(1), time(3))])))}
  ${broad(more('editing', docs(site, 'write/change-a-text')), `${shown('edit', t.editAlt, 'phone-top', 'tablet')}
      ${to(p.editing.rows, [, docs(site, 'write/sections'), , docs(site, 'write/old-version')])}`)}
  ${broad(more('ai', docs(site, 'write/ai-help')), `${shown('review', t.reviewAlt, 'phone-review', 'tablet-review')}
      ${to(p.ai.rows, [, docs(site, 'write/claude')])}`)}
  ${part(more('design', docs(site, 'build/design')), to(p.design.rows, [, , docs(site, 'build/dark-mode'), docs(site, 'build/layouts')]))}
  ${part(more('languages', docs(site, 'write/translate')), to(p.languages.rows))}
  ${part(more('forms', docs(site, 'run/forms')), to(p.forms.rows))}
  ${part(more('search', docs(site, 'write/google')), to(p.search.rows, [, , docs(site, 'write/address')]))}
  ${part(more('review', address(t, 'teams')), to(p.review.rows))}
  ${part(more('api', docs(site, 'build/content-api')), to(p.api.rows, [docs(site, 'build/content-types'), , docs(site, 'build/webhooks'), docs(site, 'build/astro')]))}
  ${part({ id: 'also', ...w.also }, to(w.rest, [docs(site, 'run/backup'), address(t, 'migrate'), docs(site, 'run/roles'), docs(site, 'write/blocks'), address(t, 'security')]))}
  ${next({ ...w.next, buttons: [[address(t, 'playground'), t.tryHere], [address(t, 'pricing'), t.pricing]] })}`;
  },
};
