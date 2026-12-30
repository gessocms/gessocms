import { pricing } from '../page.mjs';
import { address, broad, docs, grid, next, opening, part, row, rows } from '../shared.mjs';
import words from '../words/pages/pricing.mjs';

/** The number at that place in a sentence of a plan, as the language writes it. The table and the cards can then never say two things. */
const number = (text, place = 0) => {
  const found = text.match(/\d(?:[\d.,]*\d)?/g)?.[place];
  if (!found) throw new Error(`pricing: number ${place + 1} is missing in "${text}"`);
  return found;
};

/** A price stays on one line, also where the currency and the number are two words. */
const whole = (text) => text.replace(/(?<=\$) (?=\d)/g, '\u00a0');

/** The plans side by side. What stands here comes from `plans` of the start page, and only the names of the rows from this one. */
export function sides({ t, w: { cells: c, lines } }) {
  const [own, site, pro, studio, franchise, enterprise] = t.plans;
  const [, , , [, sitePeople, siteSpace, siteMessages, , siteBackups]] = site;
  const [, , , [, proRoom, proLocations, , , proBackups]] = pro;
  const [, , , [, studioRoom, studioSites]] = studio;
  const as = ([name]) => c.as(name);
  return Object.entries({
    price: [`${own[1]} ${own[2]}`, `${site[1]} ${site[2]}`, `${pro[1]} ${pro[2]}`, `${studio[1]} ${studio[2]}. ${studioSites}`, `${franchise[1]} ${franchise[2]}`, `${enterprise[1]} ${enterprise[2]}`].map(whole),
    server: [c.you, c.we, c.we, c.we, c.we, c.both],
    websites: [c.any, '1', '1', number(studio[2]), c.agreed, c.agreed],
    people: [c.any, number(sitePeople), number(proRoom), number(studioRoom), c.agreed, c.need],
    space: [c.room, c.space(number(siteSpace)), c.space(number(proRoom, 1)), c.together(c.space(number(studioRoom, 1))), c.agreed, as(pro)],
    messages: [c.room, number(siteMessages), number(proRoom, 2), as(pro), c.agreed, as(pro)],
    locations: [c.any, c.no, c.upTo(number(proLocations)), as(pro), c.agreed, as(pro)],
    approval: [c.yes, c.no, c.yes, c.yes, c.yes, c.yes],
    copy: [c.yes, c.no, c.yes, c.yes, c.yes, c.yes],
    accounts: [c.yes, c.no, c.no, c.no, c.yes, c.yes],
    backups: [c.nightly, c.kept(number(siteBackups)), c.kept(number(proBackups)), as(pro), as(studio), as(pro)],
    help: t.plans.map(([, , , brings]) => brings.at(-1)),
  }).map(([line, cells]) => [lines[line], ...cells]);
}

export default {
  id: 'pricing', words,
  main: (d) => {
    const { site, t, w } = d;
    const [, [, from]] = t.plans;
    const there = [, address(t, 'small-business'), address(t, 'teams'), address(t, 'agencies'), address(t, 'franchise'), address(t, 'enterprise')];
    const answers = [, , , docs(site, 'run/take-along'), docs(site, 'run/move'), address(t, 'migrate'), docs(site, 'write/ai-help')];
    return `${opening({ ...w, headline: w.from(whole(from)) })}
  ${pricing(d)}
  ${part(w.which, rows(w.fits.map((text, i) => row([t.plans[i][0], text], there[i]))))}
  ${broad({ id: 'compare', ...w.beside }, `<div class="wide-table">${grid({ id: 'plans-side-by-side', caption: w.caption, columns: [`<span class="unseen">${w.what}</span>`, ...t.plans.map(([name]) => name)] }, sides(d))}</div>`)}
  ${part({ id: 'questions', ...w.before, more: [docs(site, 'run/license'), w.license] }, rows(w.questions.map((one, i) => row(one, answers[i]))))}
  ${next({ ...w.next, buttons: [[`mailto:${site.sales}`, t.write], [`${t.path}#install`, site.install ? t.installGesso : t.build]] })}`;
  },
};
