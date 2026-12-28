/**
 * What a search box on a published page does. Loads only on pages that have one, and reads
 * `search-index.json` once somebody goes to the box. That names files with the words of all
 * pages, of which only those are loaded that can have a word of the question.
 * `crates/gesso-render/src/lookup.rs` writes them.
 */
type Entry = [url: string, title: string, section: string, line: string];
type Room = { pages: string[]; words: [first: string, name: string][] };
type List = { in: number; rooms: Room[] };

const MOST = 8;
/** Files of words that one word may take from each room. Few letters could want half the site. */
const FILES = 3;
const UNSPACED = '\u0e00-\u0eff\u1000-\u109f\u1780-\u17ff\u3040-\u30ff\u3400-\u9fff\uf900-\ufaff\u{20000}-\u{3ffff}';
const RUNS = new RegExp(`[${UNSPACED}]+|[^${UNSPACED}]+`, 'gu');

/** The words of a text as `gesso_core::terms` reads them. */
export const terms = (text: string): string[] =>
  (
    text
      .normalize('NFKD')
      .toLowerCase()
      .replace(/[\p{M}\u00ad]/gu, '')
      .replace(/ß/g, 'ss')
      .replace(/ς/g, 'σ')
      .match(/[\p{Alphabetic}\p{N}]+/gu) ?? []
  ).flatMap((run) =>
    run.match(RUNS)!.flatMap((word) => {
      const letters = [...word];
      // Written without spaces: two letters at a time.
      return word.search(new RegExp(`[${UNSPACED}]`, 'u')) ? [letters.slice(0, 32).join('')] : letters.map((one, at) => one + (letters[at + 1] ?? ''));
    }),
  );

/** What to look for. The last letter of a run without spaces is in the pair before it. */
const asked = (text: string) =>
  terms(text)
    .filter((word, at, all) => word.length > 1 || !new RegExp(`^[${UNSPACED}]`, 'u').test(word) || !all[at - 1]?.endsWith(word))
    // "The book" is one word in Arabic. Every page has it without the article too.
    .map((word) => word.replace(/^ال(?=...)/, ''));

/** The files that can have a word that begins like this. */
export const filesFor = (words: Room['words'], word: string): string[] =>
  words.filter(([first], at) => (first <= word || first.startsWith(word)) && !(words[at + 1]?.[0] <= word)).slice(0, FILES).map(([, name]) => name);

/** The pages that have the word, by number, and what it is worth there. */
export function pagesWith(file: string, word: string, found: Map<number, number>): void {
  for (const line of file.split('\n')) {
    const [own, pages] = line.split(' ');
    const at = own.indexOf(word);
    if (at < 0) continue;
    let page = 0;
    for (const one of pages.split(',')) {
      page += parseInt(one, 36);
      const worth = one.endsWith('!') ? (at ? 4 : 8) : 1;
      if (worth > (found.get(page) ?? 0)) found.set(page, worth);
    }
  }
}

const files = new Map<string, Promise<unknown>>();
/** Asked again the next time when it did not come. */
const get = <T>(name: string, as: 'json' | 'text', init?: RequestInit): Promise<T> => {
  const known = files.get(name);
  if (known) return known as Promise<T>;
  const loads = fetch(name, init).then((res) => (res.ok ? res[as]() : Promise.reject(res.status)));
  files.set(name, loads);
  loads.catch(() => files.delete(name));
  return loads;
};
const list = () => get<List>(`/search-index.json`, 'json', { cache: 'no-cache' });

/** The best pages that have every word, those with it in their title first. */
export async function find(query: string): Promise<Entry[]> {
  const words = asked(query);
  if (!words.length) return [];
  const { in: many, rooms } = await list();
  const all = rooms.map(async ({ pages, words: parts }) => {
    const each = words.map(async (word) => {
      const found = new Map<number, number>();
      const texts = await Promise.all(filesFor(parts, word).map((name) => get<string>(`/media/gesso/words-${name}.txt`, 'text')));
      texts.forEach((text) => pagesWith(text, word, found));
      return found;
    });
    const [first, ...rest] = await Promise.all(each);
    return [...first].flatMap(([page, worth]) =>
      rest.every((found) => found.has(page))
        ? [{ page, worth: rest.reduce((sum, found) => sum + found.get(page)!, worth), from: pages[Math.floor(page / many)] }]
        : [],
    );
  });
  const best = (await Promise.all(all)).flat().sort((a, b) => b.worth - a.worth || a.page - b.page);
  return Promise.all(
    best.slice(0, MOST).map(async ({ page, from }) => (await get<Entry[]>(`/media/gesso/pages-${from}.json`, 'json'))[page % many]),
  );
}

function start(form: HTMLFormElement): void {
  const input = form.querySelector('input')!;
  const status = form.querySelector('p')!;
  const results = form.querySelector('ol')!;
  const show = async () => {
    const query = input.value.trim();
    // Published while this page was open: the files have other names now.
    const found = await find(query).catch(() => (files.clear(), find(query))).catch((): Entry[] => []);
    // Somebody typed on while the list was on its way.
    if (query !== input.value.trim()) return;
    const says = !query ? '' : found.length ? form.dataset.results!.replace('{n}', String(found.length)) : form.dataset.nothing!;
    status.textContent = says;
    results.replaceChildren(
      ...found.map((entry) => {
        const link = document.createElement('a');
        link.href = entry[0];
        const more = document.createElement('small');
        more.textContent = entry[3];
        link.append(entry[1], more);
        const item = document.createElement('li');
        item.append(link);
        return item;
      }),
    );
    if (query && !found.length) {
      const item = document.createElement('li');
      item.append(document.createElement('span'));
      item.firstElementChild!.textContent = says;
      results.append(item);
    }
  };
  let typed = 0;
  input.addEventListener('focus', () => void list().catch(() => {}), { once: true });
  // A word is looked for when somebody stops, not at every letter.
  input.addEventListener('input', () => {
    clearTimeout(typed);
    typed = window.setTimeout(show, 120);
  });
  form.addEventListener('submit', (event) => {
    event.preventDefault();
    void show().then(() => results.querySelector('a')?.focus());
  });
  form.addEventListener('keydown', (event) => {
    if (event.key === 'Escape') {
      input.value = '';
      void show();
      input.focus();
    }
    const way = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    if (!way) return;
    const stops = [input, ...results.querySelectorAll('a')];
    const next = stops[stops.indexOf(document.activeElement as HTMLInputElement) + way];
    if (next) (event.preventDefault(), next.focus());
  });
  // Gone when somebody goes on, and back with the words that are still there.
  form.addEventListener('focusout', ({ relatedTarget }) => {
    if (relatedTarget && !form.contains(relatedTarget as Element)) results.replaceChildren();
  });
  document.addEventListener('pointerdown', ({ target }) => {
    if (!form.contains(target as Element)) results.replaceChildren();
  });
  input.addEventListener('focus', show);
}

if (typeof document !== 'undefined') document.querySelectorAll<HTMLFormElement>('.gesso-search').forEach(start);
