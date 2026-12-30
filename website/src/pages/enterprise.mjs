import { plan } from '../page.mjs';
import { address, docs, opening, part, row, rows } from '../shared.mjs';
import words from '../words/pages/enterprise.mjs';

export default {
  id: 'enterprise', words,
  main: (d) => {
    const { site, t, w } = d;
    const to = (list, places) => rows(list.map((one, i) => row(one, places[i])));
    return `${opening({ ...w, there: address(t, 'franchise'), buttons: [[`mailto:${site.sales}`, t.write], ['#plan', w.toPlan]] })}
  ${part({ id: 'accounts', ...w.accounts, more: [docs(site, 'run/identity-provider'), w.accountsHow] }, to(w.access, [, , , docs(site, 'run/sign-in'), docs(site, 'run/what-ends')]))}
  ${part({ id: 'approval', ...w.approval, more: [docs(site, 'run/approval'), w.approvalHow] }, to(w.who, [, , , docs(site, 'run/roles')]))}
  ${part({ id: 'log', ...w.log }, to(w.kept, [docs(site, 'run/activity'), , , docs(site, 'run/backup')]))}
  ${part({ id: 'secured', dark: true, ...w.secured, more: [address(t, 'security'), w.securedHow] }, rows(w.facts))}
  ${part({ id: 'server', ...w.server }, to(w.own, [docs(site, 'run/install'), docs(site, 'run/internet'), `${docs(site, 'run/security')}#requests-to-other-servers`, site.repo]))}
  ${part({ id: 'plan', ...w.plan, more: [address(t, 'pricing'), w.allPlans] }, `<ul class="plans one">
      ${plan(d, 5)}
    </ul>`)}`;
  },
};
