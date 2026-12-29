import server from 'virtual:server-words';
import { shorter } from '../ui/time';
import { t } from '../words';
import { NAMES, remember } from './said';

interface Pattern {
  fits: RegExp;
  /** The name of each hole, and whether it stands between quotation marks. */
  holes: { name: string; quoted: boolean }[];
  own: string;
  fixed: number;
}

const HOLE = /\{(\w+)\}/g;
/** "is" or "are" behind names, which may have spaces. */
const ONE_WORD = /^(are|is|verb)$/;
const escaped = (text: string) => text.replace(/[\\^$.*+?()[\]{}|]/g, '\\$&');

/** The texts with something filled in. The one that says most itself comes first, so a short one never takes the place of it. */
export function patterns(words: Record<string, string>): Pattern[] {
  const out: Pattern[] = [];
  for (const [text, own] of Object.entries(words)) {
    const holes = [...text.matchAll(HOLE)];
    if (!holes.length) continue;
    let from = 0;
    let source = '';
    for (const { 0: whole, 1: name, index } of holes) {
      source += escaped(text.slice(from, index)) + (ONE_WORD.test(name) ? '(\\S+)' : '([^]*?)');
      from = index + whole.length;
    }
    out.push({
      fits: new RegExp(`^${source}${escaped(text.slice(from))}$`),
      holes: holes.map(({ 1: name, index }) => ({ name, quoted: /[“"]/.test(text[index - 1] ?? '') })),
      own,
      fixed: text.replace(HOLE, '').length,
    });
  }
  return out.sort((a, b) => b.fixed - a.fixed);
}

let filled: Pattern[] | undefined;
const done = new Map<string, string>();

/** One text of the server in the language of this build, or as it is when the server did not write it. */
export function inOwnWords(said: string): string {
  const has = done.get(said);
  if (has !== undefined) return has;
  const own = find(said);
  if (done.size > 5000) done.clear();
  done.set(said, own);
  if (own !== said) remember(own, said);
  return own;
}

function find(said: string): string {
  if (Object.hasOwn(server, said)) return server[said];
  if (said.length > 1000 || !said.includes(' ')) return said;
  for (const { fits, holes, own } of (filled ??= patterns(server))) {
    const values = fits.exec(said);
    if (!values) continue;
    const given = new Map(holes.map(({ name, quoted }, at) => [name, quoted ? values[at + 1] : part(values[at + 1])]));
    return own.replace(HOLE, (whole, name: string) => given.get(name) ?? whole);
  }
  return said;
}

const COUNTED: Record<string, (count: number) => string> = {
  price: (count) => t('api.answers.prices', { count }),
  text: (count) => t('api.answers.texts', { count }),
  picture: (count) => t('api.answers.pictures', { count }),
  page: (count) => t('api.answers.pages', { count }),
  item: (count) => t('api.answers.items', { count }),
  place: (count) => t('api.answers.places', { count }),
  file: (count) => t('api.answers.files', { count }),
};

/** Where a short English month stands here says which one it is. */
const MONTHS = 'janfebmaraprmayjunjulaugsepoctnovdec';
/** `5 January 2027`, `3 Jul 2030, 0:04 Lisbon time` or `3 Jul 2030, 0:04 UTC`. */
const MOMENT = /^(\d{1,2}) ([A-Z][a-z]{2})[a-z]* (\d{4})(?:, (\d{1,2}):(\d{2}) (.+))?$/;

/** A day the server wrote, the way this language writes it. It is on the clock the server names, so nothing is counted over. */
function moment(value: string): string | undefined {
  const [, day, name, year, hour, minute, clock] = MOMENT.exec(value) ?? [];
  const month = name ? MONTHS.indexOf(name.toLowerCase()) / 3 : -1;
  if (!Number.isInteger(month) || month < 0) return undefined;
  const at = Date.UTC(Number(year), month, Number(day), Number(hour ?? 0), Number(minute ?? 0));
  const time = hour === undefined ? {} : ({ hour: 'numeric', minute: '2-digit' } as const);
  const said = shorter(new Intl.DateTimeFormat(undefined, { day: 'numeric', month: 'short', year: 'numeric', ...time, timeZone: 'UTC' }).format(at));
  if (hour === undefined) return said;
  const [, city] = /^(.+) time$/.exec(clock) ?? [];
  return `${said} ${city ? t('publish.zones.place', { city }) : clock}`;
}

/** What fills a hole: a sentence or some small words of the server, a number of things, a day, or several of these. Anything else is a name. */
function part(value: string): string {
  const [, space, text] = /^(\s*)([^]*)$/.exec(value)!;
  if (!text) return value;
  const at = moment(text);
  if (at) return space + at;
  // `: “Cover”, “Photos”, 4 more`
  const [, named, rest] = /^([^]+), (\d+) more$/.exec(text) ?? [];
  if (named) return space + `${named}, ${t('api.answers.more', { count: rest })}`;
  const [, count, what] = /^(\d+) ([a-z]+?)s?$/.exec(text) ?? [];
  if (what && Object.hasOwn(COUNTED, what)) return space + COUNTED[what](Number(count));
  if (what === 'more') return space + t('api.answers.more', { count });
  if (/^\p{Ll}/u.test(text) || /[.?!]$/.test(text)) {
    const own = Object.hasOwn(server, text) ? server[text] : inOwnWords(text);
    if (own !== text) return space + own;
  }
  // “Cover”, “Photos” and 3 more: only what the server puts together, so a name with an "and" in it stays whole.
  const joined = /^(.+) and (.+)$/.exec(text);
  if (joined && [...joined[1].split(', '), joined[2]].every((one) => /^[“/\d]|^the /.test(one)))
    return space + t('api.answers.and', { first: joined[1].split(', ').map(part).join(', '), last: part(joined[2]) });
  return value;
}

const SENTENCES = new Set(['message', 'detail', 'why', 'reason', 'error', 'lastError', 'problem', 'hint']);
/** What the server says for an app that gave no note. Any other is somebody's own. */
const OWN_NOTE = /^(?:New page: |New in [^:]+: |Add the file ")/;
/** Several sentences in a list. */
const LISTED = new Set(['problems']);
const NAMED = new Set(['title', 'name', 'singular_name', 'label', 'description', 'summary', 'stop']);
type Bag = Record<string, unknown>;

/** The answer with the words of this language. What somebody has written themselves stays as it is. */
export function inWords(answer: unknown, path: string): unknown {
  const names = NAMES.test(path);
  const change = (value: unknown): void => {
    if (Array.isArray(value)) return value.forEach(change);
    if (!value || typeof value !== 'object') return;
    const bag = value as Bag;
    // A request, also on Home and in the news, or something found on a page: the server made up its title.
    const made = typeof bag.level === 'string' || (typeof bag.kind === 'string' && /\.|^request/.test(bag.kind));
    for (const [key, one] of Object.entries(bag)) {
      if (LISTED.has(key) && Array.isArray(one)) bag[key] = one.map((said) => (typeof said === 'string' ? inOwnWords(said) : (change(said), said)));
      else if (typeof one !== 'string') change(one);
      else if (SENTENCES.has(key) || (key === 'note' && OWN_NOTE.test(one)) || (made && key === 'title')) bag[key] = inOwnWords(one);
      else if (names && NAMED.has(key) && Object.hasOwn(server, one)) bag[key] = server[one];
    }
  };
  change(answer);
  return answer;
}
