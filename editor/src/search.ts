/**
 * What a search box on a published page does. Loads only on pages that have one, and reads
 * `search.json`, which is written when the site is published, once somebody goes to the box.
 */
type Entry = [url: string, title: string, section: string, description: string, text: string];

const MOST = 8;
let index: Promise<Entry[]> | undefined;

/** Without capitals and accents, one character for each, so that places stay the same. */
export const fold = (text: string): string =>
  Array.from(text, (one) => {
    const [plain] = one.normalize('NFD').toLowerCase();
    return plain.length === one.length ? plain : one;
  }).join('');

/** The pages that have every word, those with it in their title first. */
export function find(entries: Entry[], query: string): Entry[] {
  const words = fold(query).split(/\s+/).filter(Boolean);
  if (!words.length) return [];
  const scored = entries.flatMap((entry) => {
    const [, title, ...rest] = entry.map(fold);
    const worth = words.map((word) => {
      const at = title.indexOf(word);
      if (at >= 0) return at === 0 || /\s/.test(title[at - 1]) ? 8 : 4;
      return rest.findIndex((text) => text.includes(word)) >= 0 ? 1 : 0;
    });
    return worth.includes(0) ? [] : [{ entry, worth: worth.reduce<number>((a, b) => a + b, 0) }];
  });
  return scored.sort((a, b) => b.worth - a.worth).slice(0, MOST).map(({ entry }) => entry);
}

/** A line of the page around the first word that was found, or its description. */
export function around([, , , description, text]: Entry, query: string): string {
  const [word] = fold(query).split(/\s+/).filter(Boolean);
  const at = fold(text).indexOf(word);
  if (at < 0 || fold(description).includes(word)) return description || text.slice(0, 120);
  const from = at < 40 ? 0 : text.indexOf(' ', at - 40) + 1;
  return (from ? '…' : '') + text.slice(from, from + 120).trim() + (from + 120 < text.length ? '…' : '');
}

/** Each language of a site has a list of its own. */
const load = (list = '/search.json') =>
  (index ??= fetch(list)
    .then((res) => (res.ok ? res.json() : Promise.reject(res.status)))
    .then(({ pages }) => pages)
    // Asked again the next time somebody goes to the box.
    .catch(() => ((index = undefined), [])));

function start(form: HTMLFormElement): void {
  const input = form.querySelector('input')!;
  const status = form.querySelector('p')!;
  const list = form.querySelector('ol')!;
  const show = async () => {
    const query = input.value.trim();
    const found = query ? find(await load(form.dataset.index), query) : [];
    // Somebody typed on while the list was on its way.
    if (query !== input.value.trim()) return;
    const says = !query ? '' : found.length ? form.dataset.results!.replace('{n}', String(found.length)) : form.dataset.nothing!;
    status.textContent = says;
    list.replaceChildren(
      ...found.map((entry) => {
        const link = document.createElement('a');
        link.href = entry[0];
        const more = document.createElement('small');
        more.textContent = around(entry, query);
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
      list.append(item);
    }
  };
  input.addEventListener('focus', () => load(form.dataset.index), { once: true });
  input.addEventListener('input', show);
  form.addEventListener('submit', (event) => {
    event.preventDefault();
    void show().then(() => list.querySelector('a')?.focus());
  });
  form.addEventListener('keydown', (event) => {
    if (event.key === 'Escape') {
      input.value = '';
      void show();
      input.focus();
    }
    const way = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    if (!way) return;
    const stops = [input, ...list.querySelectorAll('a')];
    const next = stops[stops.indexOf(document.activeElement as HTMLInputElement) + way];
    if (next) (event.preventDefault(), next.focus());
  });
  // Gone when somebody goes on, and back with the words that are still there.
  form.addEventListener('focusout', ({ relatedTarget }) => {
    if (relatedTarget && !form.contains(relatedTarget as Element)) list.replaceChildren();
  });
  document.addEventListener('pointerdown', ({ target }) => {
    if (!form.contains(target as Element)) list.replaceChildren();
  });
  input.addEventListener('focus', show);
}

if (typeof document !== 'undefined') document.querySelectorAll<HTMLFormElement>('.gesso-search').forEach(start);
