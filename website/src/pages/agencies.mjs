import { plan } from '../page.mjs';
import { address, broad, docs, grid, linked, next, opening, part, row, rows } from '../shared.mjs';
import words from '../words/pages/agencies.mjs';

/** Who may do it: Contributor, Editor, Editor who may change the design, Owner. As in docs-site/content/run/roles.md. `m` is "if you allow it". */
const RIGHTS = { words: 'yyyy', section: 'yyyy', publish: 'nyyy', menu: 'nyyy', messages: 'nmmy', design: 'nnyy', settings: 'nnny' };

export default {
  id: 'agencies', words,
  main: (d) => {
    const { site, t, w } = d;
    const to = (list, places) => rows(list.map((one, i) => row(one, places[i])));
    return `${opening({ ...w, buttons: [['#cost', w.cost], [docs(site, 'run/agency'), w.how]] })}
  ${broad({ id: 'client', ...w.client, more: [docs(site, 'run/roles'), w.allRights] }, `${grid({ id: 'rights', caption: w.caption, columns: [`<span class="unseen">${w.what}</span>`, ...w.roles] }, Object.entries(RIGHTS).map(([right, who]) => [w.rights[right], ...[...who].map((one) => w.may[one])]))}
    <p class="note">${linked(w.ownRole, `${docs(site, 'run/roles')}#roles-of-your-own`)}</p>`)}
  ${part(w.before, to(w.checks, [docs(site, 'run/approval'), docs(site, 'write/show-a-draft'), docs(site, 'build/staging')]))}
  ${part({ ...w.many, more: [docs(site, 'run/agency'), w.manyHow] }, to(w.screen, [, , , , address(t, 'migrate')]))}
  ${part(w.leave, to(w.leaving, [docs(site, 'run/move'), docs(site, 'run/take-along'), docs(site, 'run/close'), docs(site, 'run/support')]))}
  ${broad({ id: 'cost', ...w.pay, more: [address(t, 'pricing'), w.allPlans] }, `<ul class="plans two">
      ${plan(d, 0)}
      ${plan(d, 3)}
    </ul>`)}
  ${next({ ...w.next, buttons: [[`${t.path}#install`, site.install ? t.installGesso : t.build], [address(t, 'playground'), t.tryHere]] })}`;
  },
};
