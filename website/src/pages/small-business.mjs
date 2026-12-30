import { finished, plan } from '../page.mjs';
import { address, broad, docs, next, opening, part, row, rows } from '../shared.mjs';
import words from '../words/pages/small-business.mjs';

export default {
  id: 'small-business', words,
  main: (d) => {
    const { site, t, w } = d;
    const to = (list, places) => rows(list.map((one, i) => row(one, places[i])));
    return `${opening({ ...w, buttons: [[address(t, 'playground'), t.tryHere], ['#cost', w.cost]] })}
  ${part({ id: 'change', ...w.change, more: [docs(site, 'write/change-a-text'), w.changeHow] }, to(w.daily, [, , docs(site, 'write/details'), docs(site, 'write/old-version')]))}
  ${finished(d)}
  ${part({ id: 'found', ...w.found }, to(w.reach, [docs(site, 'run/forms'), docs(site, 'write/google'), , docs(site, 'write/translate')]))}
  ${part({ id: 'old', ...w.old, more: [address(t, 'migrate'), w.oldHow] }, rows(w.brings))}
  ${broad({ id: 'cost', ...w.pay, more: [address(t, 'pricing'), w.allPlans] }, `<ul class="plans two">
      ${plan(d, 0)}
      ${plan(d, 1)}
    </ul>`)}
  ${next({ ...w.next, buttons: [[address(t, 'playground'), t.tryHere], [`${t.path}#install`, site.install ? t.installGesso : t.build]] })}`;
  },
};
