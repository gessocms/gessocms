import { plan } from '../page.mjs';
import { address, docs, opening, part, row, rows } from '../shared.mjs';
import words from '../words/pages/enterprise.mjs';

export default {
  id: 'enterprise', words,
  main: (d) => {
    const { site, t, w } = d;
    const to = (list, places) => rows(list.map((one, i) => row(one, places[i])));
    return `${opening({ ...w, buttons: [[`mailto:${site.sales}`, t.write], ['#plan', w.toPlan]] })}
  ${part({ id: 'locations', ...w.locations, more: [docs(site, 'run/locations'), w.locationsHow] }, to(w.one, [, , , , , `${docs(site, 'run/brand-network')}#many-of-them-on-one-server`]))}
  ${part({ id: 'people', ...w.people }, to(w.who, [docs(site, 'run/approval'), , docs(site, 'run/roles'), docs(site, 'run/identity-provider'), docs(site, 'run/what-ends')]))}
  ${part({ id: 'log', ...w.log }, to(w.kept, [docs(site, 'run/activity'), , , docs(site, 'run/backup')]))}
  ${part({ id: 'secured', dark: true, ...w.secured, more: [address(t, 'security'), w.securedHow] }, rows(w.facts))}
  ${part({ id: 'server', ...w.server }, to(w.own, [docs(site, 'run/install'), docs(site, 'run/internet'), `${docs(site, 'run/security')}#requests-to-other-servers`, site.repo]))}
  ${part({ id: 'plan', ...w.plan, more: [address(t, 'pricing'), w.allPlans] }, `<ul class="plans one">
      ${plan(d, 4)}
    </ul>`)}`;
  },
};
