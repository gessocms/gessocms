import { plan } from '../page.mjs';
import { address, docs, opening, part, row, rows } from '../shared.mjs';
import words from '../words/pages/teams.mjs';

export default {
  id: 'teams', words,
  main: (d) => {
    const { site, t, w } = d;
    const to = (list, places) => rows(list.map((one, i) => row(one, places[i])));
    return `${opening({ ...w, buttons: [['#plan', w.toPlan], [address(t, 'playground'), t.tryHere]] })}
  ${part({ id: 'together', ...w.together, more: [docs(site, 'write/together'), w.togetherHow] }, to(w.writing, [, , docs(site, 'write/comments')]))}
  ${part({ id: 'approve', ...w.approve }, to(w.before, [docs(site, 'run/approval'), docs(site, 'write/review'), , docs(site, 'write/show-a-draft')]))}
  ${part({ id: 'ahead', ...w.ahead }, to(w.planned, [docs(site, 'write/later'), , docs(site, 'write/releases')]))}
  ${part({ id: 'roles', ...w.roles, more: [docs(site, 'run/roles'), w.allRights] }, to(w.who, [, `${docs(site, 'run/roles')}#roles-of-your-own`]))}
  ${part({ id: 'plan', ...w.plan, more: [address(t, 'pricing'), w.allPlans] }, `<ul class="plans one">
      ${plan(d, 2)}
    </ul>`)}`;
  },
};
