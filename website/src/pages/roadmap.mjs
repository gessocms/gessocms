import { address, docs, next, opening, part, row, rows } from '../shared.mjs';
import words from '../words/pages/roadmap.mjs';

/** The same as docs/ROADMAP.md, shorter. Whoever changes one changes the other. */
export default {
  id: 'roadmap', words,
  main: ({ site, t, w, speed }) => {
    const file = (path) => `${site.repo}/blob/main/${path}`;
    const today = ['write', 'run/approval', 'run/locations', 'run/import', 'run', 'build'];
    return `${opening({ ...w, buttons: [[file('docs/ROADMAP.md'), w.read]] })}
  ${part({ id: 'today', headline: w.today, lead: w.todayLead, more: [address(t, 'changelog'), w.todayMore] }, rows(w.does.map((one, i) => row(one, docs(site, today[i])))))}
  ${part({ id: 'now', headline: w.now, lead: w.nowLead }, rows([
    row(w.large, `${address(t, 'benchmarks')}#everyday`),
    // Done once data/speed.json has its results.
    ...(speed.place ? [] : [row(w.others, `${address(t, 'benchmarks')}#repeat`)]),
  ]))}
  ${part({ id: 'planned', headline: w.planned, lead: w.plannedLead, more: [file('docs/GOOD_FIRST_ISSUES.md'), w.plannedMore] }, rows(w.plans))}
  ${part({ id: 'not', headline: w.not, lead: w.notLead, more: [address(t, 'compare/wordpress'), w.notMore] }, rows(w.without))}
  ${next({ ...w.end, buttons: [[`${site.repo}/issues/new/choose`, w.write], [`${t.path}#install`, site.install ? t.installGesso : t.build]] })}`;
  },
};
