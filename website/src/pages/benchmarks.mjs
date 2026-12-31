import { address, broad, commands, docs, grid, next, opening, part, row, rows } from '../shared.mjs';
import { speed } from '../page.mjs';
import words from '../words/pages/benchmarks.mjs';

/** Before and after, with the pull request that measured them. All of them stand in docs/BENCHMARKS.md, under "Everyday work on a large site". Their names are `work` in the words, in this order. */
export const WORK = [
  [[127, 'ms'], [0.5, 'ms'], 93],
  [[59, 'ms'], [7.3, 'ms'], 97],
  [[5.1, 's'], [0.59, 's'], 97],
  [[1013, 'ms'], [46, 'ms'], 95],
  [[4.2, 's'], [55, 'ms'], 96],
  [[3.4, 's'], [0.22, 's'], 98],
  [[1.9, 's'], [0.1, 's'], 105],
  [[83, 's'], [2, 's'], 94],
];

/** The words need not wait for data/speed.json: without it, the tables with other systems are not there, and nothing says so. */
export default {
  id: 'benchmarks', words,
  main: (d) => {
    const { site, t, w } = d, file = (path) => `${site.repo}/blob/main/${path}`, pull = (number) => `${site.repo}/pull/${number}`;
    const time = ([value, unit]) => `${value.toLocaleString(t.number)} ${unit}`;
    return `${opening({ ...w, buttons: [['#repeat', w.repeat], [file('docs/BENCHMARKS.md'), w.all]] })}
  ${speed(d)}
  ${part({ id: 'ahead', headline: w.ahead, lead: w.aheadLead }, rows([
    row(w.nginx, pull(106)), w.cache, w.notice, row(w.both, `${docs(site, 'run/proxy')}#serve-the-finished-folder`), row(w.first, file('docs/benchmarks/README.md#where-others-do-better')),
  ]))}
  ${broad({ id: 'everyday', headline: w.everyday, lead: w.everydayLead }, `<div class="everyday">${grid({ id: 'everyday-table', caption: w.caption, columns: w.columns }, w.work.map(([name, more], i) => {
    const [before, after, number] = WORK[i];
    return [`${name} <small>${more}</small>`, time(before), `<strong>${time(after)}</strong>`, `<a href="${pull(number)}">#${number}</a>`];
  }))}</div>
      ${rows([w.read, w.same, row(w.version, file('CHANGELOG.md'))])}`)}
  ${part({ id: 'repeat', headline: w.method, lead: w.methodLead, more: [`${site.repo}/tree/main/bench`, w.methodMore] }, `${rows(w.rules)}
      ${commands(t, w.docker, [`git clone ${site.repo}`, 'cd gessocms/bench', 'node run.mjs gesso --quick --posts 20', '(cd ../e2e &amp;&amp; npm ci)', 'node run.mjs all --browser &lt;Chromium&gt;'])}
      <p class="note">${w.need}</p>
      <p class="unseen" role="status"></p>`)}
  ${next({ ...w.end, buttons: [[`${site.repo}/issues/new/choose`, w.write], [address(t, 'changelog'), w.onward]] })}`;
  },
};
