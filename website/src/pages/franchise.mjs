import { plan } from '../page.mjs';
import { address, docs, opening, part, row, rows } from '../shared.mjs';
import words from '../words/pages/franchise.mjs';

export default {
  id: 'franchise', words,
  main: (d) => {
    const { site, t, w } = d;
    const to = (list, places) => rows(list.map((one, i) => row(one, places[i])));
    const locations = docs(site, 'run/locations'), brand = docs(site, 'run/brand-network');
    return `${opening({ ...w, buttons: [[`mailto:${site.sales}`, t.write], ['#plan', w.toPlan]] })}
  ${part({ id: 'change', ...w.change, more: [locations, w.changeHow] }, to(w.once, [, , , , `${brand}#many-of-them-on-one-server`]))}
  ${part({ id: 'decide', ...w.decide }, to(w.who, [, , , , `${docs(site, 'run/roles')}#roles-of-your-own`, docs(site, 'run/approval')]))}
  ${part({ id: 'begin', ...w.begin }, to(w.bring, [`${docs(site, 'run/import')}#many-locations`, `${locations}#bring-your-locations`, brand]))}
  ${part({ id: 'plan', ...w.plan, more: [address(t, 'pricing'), w.allPlans] }, `<ul class="plans one">
      ${plan(d, 4)}
    </ul>`)}`;
  },
};
