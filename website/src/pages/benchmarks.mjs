import { address, broad, commands, docs, grid, next, opening, part, row, rows } from '../shared.mjs';
import { MORE, SYSTEMS } from '../page.mjs';
import words from '../words/pages/benchmarks.mjs';

/** Everyday work with 20,000 posts, before and after a repair, with the pull request that measured it. /features takes the second number of some. All of them stand in docs/BENCHMARKS.md, under "Everyday work on a large site". */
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

/** The three that stand beside one another. */
const BESIDE = ['gesso', 'wordpress', 'wordpress-cache'];

/** Large numbers are cut to thousands, as another round gives others anyway. */
const rate = (t, value) => (value < 10000 ? Math.round(value / 10) * 10 : Math.floor(value / 1000) * 1000).toLocaleString(t.number);

/** The table of Gesso and WordPress: how to read a number of data/comparison.json, how to write it, and whether more is better. The names are `beside` in the words, in this order. */
const ROWS = [
  [(one) => one.memoryMB, (t, value) => `${value} MB`],
  [(one) => one.startMs, (t, value) => `${(value / 1000).toLocaleString(t.number, { maximumFractionDigits: 1 })} s`],
  [(one) => one.websiteChangeMs, (t, value) => `${value} ms`],
  [(one) => one.postBytes, (t, value) => `${Math.round(value / 1000)} KB`],
  [(one) => one.websitePerSecond, rate, true],
  [(one) => one.apiPerSecond, rate, true],
];

/** The numbers come from data/comparison.json, which scripts/compare.mjs fills from one run of bench/. */
export default {
  id: 'benchmarks', words,
  main: (d) => {
    const { site, t, w, comparison: { date, posts, cpu, systems } } = d, file = (path) => `${site.repo}/blob/main/${path}`, pull = (number) => `${site.repo}/pull/${number}`;
    const day = new Date(date).toLocaleDateString(t.number, { dateStyle: 'long', timeZone: 'UTC' });
    const name = (id) => (t.systems[id] ?? [...SYSTEMS, ...MORE].find(([one]) => one === id)[1]);
    const none = `<span aria-label="${w.none}">–</span>`, atLeast = (one, text) => (one.atLeast ? `${w.atLeast} ${text}` : text);
    const beside = BESIDE.map((id) => systems.find(({ system }) => system === id));
    const cells = ROWS.map(([of, write, more]) => {
      const values = beside.map(of), best = (more ? Math.max : Math.min)(...values.filter((value) => value !== null));
      return beside.map((one, i) => {
        if (values[i] === null) return none;
        const text = of === ROWS[4][0] ? atLeast(one, write(t, values[i])) : write(t, values[i]);
        return values[i] === best ? `<strong>${text}</strong>` : text;
      });
    });
    const change = (one) => one.websiteChangeMs ?? one.apiChangeMs;
    return `${opening({ ...w, buttons: [['#repeat', w.repeat], [file('docs/benchmarks/README.md'), w.all]] })}
  ${broad({ id: 'wordpress', headline: w.versus, lead: w.versusLead }, `<div class="versus">${grid({ id: 'versus-table', caption: w.caption(day, posts), columns: [w.what, ...BESIDE.map(name)] }, w.beside.map(([what, more], i) => [`${what} <small>${more}</small>`, ...cells[i]]))}</div>
      ${rows([w.ships, w.why, w.database, [w.where[0], w.where[1](cpu)]])}`)}
  ${broad({ id: 'others', headline: w.others, lead: w.othersLead }, `<div class="versus">${grid({ id: 'others-table', caption: `${w.every(systems.length)} ${w.caption(day, posts)}`, columns: w.columns }, systems.map((one) => [name(one.system),
    `${one.memoryMB} MB`,
    one.websitePerSecond === null ? none : atLeast(one, rate(t, one.websitePerSecond)),
    one.apiPerSecond === null ? none : rate(t, one.apiPerSecond),
    `${change(one).toLocaleString(t.number)} ms`,
  ]))}</div>
      <p class="note">${w.dash}</p>`)}
  ${part({ id: 'ahead', headline: w.ahead, lead: w.aheadLead }, rows([
    row(w.nginx, pull(106)), w.cache, w.notice, row(w.both, `${docs(site, 'run/proxy')}#serve-the-finished-folder`), row(w.first, file('docs/benchmarks/README.md#where-others-do-better')),
  ]))}
  ${part({ id: 'repeat', headline: w.method, lead: w.methodLead, more: [`${site.repo}/tree/main/bench`, w.methodMore] }, `${rows(w.rules)}
      ${commands(t, w.docker, [`git clone ${site.repo}`, 'cd gessocms/bench', 'node run.mjs gesso --quick --posts 20', '(cd ../e2e &amp;&amp; npm ci)', 'node run.mjs all --browser &lt;Chromium&gt;'])}
      <p class="note">${w.need}</p>
      <p class="unseen" role="status"></p>`)}
  ${next({ ...w.end, buttons: [[`${site.repo}/issues/new/choose`, w.write], [address(t, 'changelog'), w.onward]] })}`;
  },
};
