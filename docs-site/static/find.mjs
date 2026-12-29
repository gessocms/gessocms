/** Finds words in the docs: which section of which page, and the text around them. */

const SIGNS = { lt: '<', gt: '>', quot: '"', apos: "'", nbsp: ' ', amp: '&' };
const plain = (text) => String(text || '').replace(/&(#x?[0-9a-f]+|[a-z]+);/gi, (all, name) => {
  if (name[0] !== '#') return SIGNS[name.toLowerCase()] || all;
  const code = /^#x/i.test(name) ? parseInt(name.slice(2), 16) : parseInt(name.slice(1), 10);
  return code <= 0x10ffff ? String.fromCodePoint(code) : all;
});

/** Words that say nothing about what somebody looks for. */
const FILLERS = new Set(("a an and any are as at be been but by can cannot cant could did didnt do does doesnt dont for from had has have how i id if im in into is isnt it its ive "
  + "just let me my of on one or our please should so some than that the their them then there these they this to us want was we were what when where which who whom whose why will with wont would you your").split(' '));

/** Words that say a little. */
const LIGHT = new Set('all find gesso get keep leave make new page put see show site somebody something take use way website work'.split(' ').map(stem));

/** Several words that mean one thing. */
const TOGETHER = [[/\b(log|sign)(ged)? ?in(to)?\b/g, 'login'], [/\b(log|sign) ?out\b/g, 'logout'], [/\b(two|2)[ -]?(factor|step)\b/g, '2fa'], [/\bgo(es|ing)? back\b/g, 'undo'],
  [/\b(put|get|bring) ((my|our|the|a|this) )?(web ?)?site (online|live|on the web)\b/g, 'internet'], [/\bgo(es|ing)? live\b/g, 'publish'], [/\bconnect ((my|our|the|a) )?(own )?domain\b/g, 'internet domain'], [/\bhow many (people|visitors|visits|readers)\b/g, 'visitors statistics'], [/\bopening times\b/g, 'opening hours'], [/\bgoogle analytics\b/g, 'statistics'], [/\bwho (can|may|is allowed to)\b/g, 'role'], [/\bwho (changed|edited|deleted|did|published)\b/g, 'activity'],
  [/\b(own|custom) domain\b/g, 'domain'], [/\b((can ?no|do no|does no|can'|don'|doesn')t (visitors |people |anybody |anyone )?(see|show|appear)|not (visible|showing|there yet))\b/g, 'publish see']];

/** What people say, and the words that the docs use for it. */
const ALSO = Object.fromEntries(Object.entries({
  'photo image img pic screenshot': 'picture',
  'video movie youtube mp4 music podcast audio': 'film sound',
  'pdf document attachment word': 'file',
  'article news blogpost': 'post',
  'homepage frontpage start': 'home',
  'nav navigation navbar': 'menu',
  'url slug link': 'address',
  'domain dns hostname': 'internet address',
  'colour color palette': 'color design',
  'font typeface typography': 'font design',
  'logo favicon': 'logo header',
  'look style theme layout': 'design',
  'phone': 'phone tablet',
  'mobile smartphone iphone android responsive tablet': 'phone',
  'price typo spelling wording sentence word': 'text',
  'mistake wrong bad ugly': 'wrong',
  'bold italic heading underline': 'format',
  'telephone': 'phone',
  'hours closed holiday opening christmas': 'hours opening',
  'crop resize big large': 'size',
  'duplicate clone': 'copy',
  'map': 'embed',
  'insert place include': 'add',
  'edit modify correct fix alter update': 'change',
  'remove erase trash bin': 'delete',
  'deleted undelete recover': 'trash restore back',
  'undo revert rollback yesterday previous earlier': 'old version back',
  'live online visible golive launch release': 'publish online',
  'save saved autosave lost': 'saved',
  'schedule scheduled plan planned timer automatically': 'later planned day',
  'seo google bing ranking': 'google search',
  'facebook whatsapp instagram linkedin twitter x social share preview': 'share',
  'language spanish german french portuguese english multilingual translation': 'translate language',
  'shortcut shortcuts hotkey keyboard': 'keys',
  'boss manager approve approval permission check': 'approval approved review',
  'customer client friend': 'somebody',
  'note feedback remark annotate': 'comment',
  'chatgpt claude openai gpt gemini': 'ai app',
  'contact enquiry inquiry message messages submission': 'message form',
  'spam bot bots captcha': 'spam form',
  'login log signin locked logon': 'sign access account',
  'logout logoff': 'sign sessions',
  'password passcode forgot forgotten': 'password access',
  '2fa mfa otp authenticator factor authentication': 'second step sign',
  'coworker colleague employee staff teammate member user': 'team person',
  'log history audit who': 'activity history',
  'copy snapshot': 'backup',
  'crash broken disaster restore': 'restore back',
  'email emails mails smtp newsletter inbox': 'mail',
  'visitor visitors traffic analytics stats statistic views': 'visits statistics',
  'cookie cookies gdpr privacy consent banner': 'cookies statistics',
  'upgrade newest latest': 'update version',
  'install setup download': 'install',
  'offline maintenance hide unpublish pause': 'offline close notice',
  'free cost pay paid commercial business': 'license charge',
  'clock timezone': 'time zone',
  'hosting host vps cloud': 'server internet host',
  'migrate migration switch transfer leave': 'move import',
  'ssl https certificate': 'https internet caddy',
  'error problem bug help stuck': 'work wrong',
  'slow speed': 'performance',
  'shop store branch': 'location',
  'sheet excel csv': 'spreadsheet table',
  'plugin plugins extension addon widget': 'add-ons extension',
  'reuse template': 'shared template',
}).flatMap(([said, used]) => said.split(' ').map((word) => [stem(word), used.split(' ').map(stem)])));

/** A word without its ending: change, changes, changed and changing are the same. */
function stem(word) {
  let short = word.replace(/['’]/g, '');
  if (short.length > 4) short = short.replace(/ies$/, 'y').replace(/([^s])s$/, '$1');
  if (short.length > 5) short = short.replace(/(ing|ed)$/, '').replace(/([^aeiouls])\1$/, '$1');
  return short.length > 3 ? short.replace(/e$/, '') : short;
}
const LETTERS = /[^\p{L}\p{N}'’]+/u;
/** The words of a text without their endings, each with a space on both sides. */
const stems = (text) => ` ${text.toLowerCase().split(LETTERS).filter(Boolean).map(stem).join(' ')} `;

const part = (url, title, text) => ({ url, title, text: text.replace(/\s+/g, ' ').trim(), low: (title + ' ' + text).toLowerCase().replace(/\s+/g, ' '), head: stems(title), words: stems(title + ' ' + text) });

/** Most people write or run a site. What is for developers comes after that, unless it fits much better. */
const USE = { write: 1.35, run: 1.25 };

/**
 * The pages of the index of Zola, each cut into its sections. `topics` is the page that lists every heading
 * in the order of the text, because the index does not say what is a heading.
 */
export function pagesOf(index, topics) {
  const headings = {};
  for (const [, url, page, title] of topics.matchAll(/<a href="?(([^"#\s>]+)#[^"\s>]+)"?>([^<]+)<\/a>/g)) (headings[page] ||= []).push({ url, title: plain(title).trim() });
  return index.map((page) => {
    const body = '\n' + plain(page.body) + '\n';
    const parts = [];
    let [from, at, open] = [0, 0, { url: page.url, title: '' }];
    for (const heading of headings[page.url] || []) {
      const next = body.indexOf('\n' + heading.title + '\n', at);
      if (next < 0) continue;
      parts.push(part(open.url, open.title, body.slice(from, next)));
      at = next + 1;
      from = at + heading.title.length;
      open = heading;
    }
    parts.push(part(open.url, open.title, body.slice(from)));
    const words = parts.map((one) => one.words).join('');
    const [title, about, path] = [plain(page.title), plain(page.description), String(page.path || '')];
    return { url: page.url, title, name: stems(title), about: stems(about), path: stems(path), use: USE[path.split('/')[1]] || 1, low: `${title} ${about} ${path} ${body}`.toLowerCase(), words, heads: parts.map(({ head }) => head).join(''), dense: 1.5 / Math.max(1, Math.log2(words.length / 2000)), parts };
  });
}

/** How often a word is in a text: 1 for once, up to 2 for often, and half of that for a longer word that begins like it. */
function often(text, word) {
  const count = (what) => Math.min(text.split(what).length - 1, 5);
  const [whole, begun] = [count(` ${word} `), word.length > 2 ? count(` ${word}`) : 0];
  return whole ? 1 + (whole - 1) / 4 : begun && 0.5 + (begun - 1) / 8;
}

/** Whether two words differ in one letter: another one, one more, one less, or two that changed places. */
function near(a, b) {
  if (Math.abs(a.length - b.length) > 1) return false;
  let at = 0;
  while (at < a.length && a[at] === b[at]) at += 1;
  const [c, d] = [a.slice(at), b.slice(at)];
  return c.slice(1) === d.slice(1) || c.slice(1) === d || c === d.slice(1) || (c[0] === d[1] && c[1] === d[0] && c.slice(2) === d.slice(2));
}

/** The word of the docs that somebody most likely meant with one that is nowhere. */
function meant(pages, word) {
  const times = new Map();
  if (word.length > 3) for (const page of pages) for (const other of new Set(page.words.split(' '))) if (other[0] === word[0] && near(word, other)) times.set(other, (times.get(other) || 0) + 1);
  return [...times].sort((a, b) => b[1] - a[1])[0]?.[0];
}

/** What was typed: each word with the ways to say it, and how much it tells. A word that is on few pages tells more, up to a limit, and one that is nowhere almost nothing. */
function wanted(pages, query) {
  const said = TOGETHER.reduce((text, [many, one]) => text.replace(many, one), query.toLowerCase());
  const typed = said.split(/\s+/).map((word) => word.replace(/^[.,;:!?"“”'’()]+|[.,;:!?"“”'’()]+$/g, '')).filter(Boolean);
  const telling = typed.filter((word) => !FILLERS.has(word.replace(/['’]/g, '')));
  return (telling.length ? telling : typed).map((word) => {
    // Something like read-only, --out or <main> is looked for as it is written.
    const exact = LETTERS.test(word) ? word : '';
    const forms = [[stem(word), 1], ...(ALSO[stem(word)] || []).map((other) => [other, 0.7])];
    const has = (page) => exact ? page.low.includes(exact) : forms.some(([form]) => often(page.words + page.name, form));
    let on = pages.filter(has).length;
    if (!on && !exact) {
      const other = meant(pages, forms[0][0]);
      if (other) { forms.push([other, 0.8]); on = pages.filter(has).length; }
    }
    return { word, exact, forms, tells: !on ? 1 : Math.min(2.5, Math.log(1 + pages.length / (1 + on))) * (LIGHT.has(forms[0][0]) ? 0.3 : 1) };
  });
}

/** How well a word fits a text: the best of the ways to say it, and a little for the others. */
function fits({ forms }, text) {
  const each = forms.map(([form, worth]) => worth * often(text, form));
  const best = Math.max(...each);
  return best + (each.reduce((sum, one) => sum + one, 0) - best) / 5;
}

function excerpt(text, words) {
  const low = text.toLowerCase();
  const at = [words.map(({ word }) => word).join(' '), ...words.map(({ word }) => word), ...words.flatMap(({ forms }) => forms.map(([form]) => form))].map((word) => low.indexOf(word)).find((found) => found >= 0) ?? 0;
  const start = Math.max(0, at - 40);
  return (start ? '…' : '') + text.slice(start, start + 140) + (start + 140 < text.length ? '…' : '');
}

/** The eight best places for what somebody typed, one for each page. A page that lacks a telling word comes later, or not at all. */
export function find(pages, query) {
  const words = wanted(pages, query);
  if (!words.length) return [];
  const all = words.reduce((sum, { tells }) => sum + tells, 0);
  const phrase = words.map(({ forms }) => forms[0][0]).join(' ');
  const hits = [];
  for (const page of pages) {
    let [score, there] = [0, 0];
    for (const word of words) {
      const worth = word.exact ? (page.low.includes(word.exact) ? 4 : 0)
        : Math.max(8 * Math.min(1, fits(word, page.name)), 7 * Math.min(1, fits(word, page.path)), 4 * Math.min(1, fits(word, page.about)), 3 * Math.min(1, fits(word, page.heads)), fits(word, page.words) * page.dense);
      if (!worth) continue;
      score += worth * word.tells;
      there += word.tells;
    }
    if (there < all / 2) continue;
    const named = page.name.trim() === phrase || page.path.endsWith(` ${phrase} `);
    if (named) score += 12;
    let [best, most] = [page.parts[0], 0];
    for (const one of page.parts) {
      const here = words.reduce((sum, word) => sum + word.tells * (word.exact ? (one.low.includes(word.exact) ? 2 + Math.min(one.low.split(word.exact).length - 1, 5) : 0) : 3 * Math.min(1, fits(word, one.head)) + fits(word, one.words)), 0)
        + (one.head.includes(` ${phrase} `) ? 6 : 0) + (words.length > 1 && one.words.includes(` ${phrase} `) ? 3 : 0);
      if (here > most) [best, most] = [one, here];
    }
    // Whoever types the name of a page wants its beginning.
    if (named || words.every((word) => !word.exact && fits(word, page.name))) best = page.parts[0];
    hits.push({ url: best.url, title: page.title, section: best.title, snippet: excerpt(best.text || best.title, words), score: (score + most * page.dense) * (there / all) ** 1.5 * page.use });
  }
  return hits.sort((a, b) => b.score - a.score).slice(0, 8);
}
