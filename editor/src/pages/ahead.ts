/**
 * Fetches the files of the screens that the menu leads to, once somebody has the one they came for.
 * A click then waits for the answer about its content only. The files go into the cache of the
 * browser, nothing is run or kept in memory, and a browser that has those of this version asks for none.
 */
import { store, stored } from '../collections/remember';

type Screens = Record<string, { scripts: string[]; styles: string[] }>;

const HAS = 'gesso:ahead';
/** So a click finds a free line: a browser has six for one server. */
const LANES = 3;

/** What `screens.json` calls the screen of an address, as the server does (editor_assets.rs). */
export function screenOf(search: string): string {
  const asked = new URLSearchParams(search);
  return asked.has('collection') ? 'collection' : `tab:${asked.get('tab') || 'Overview'}`;
}
/** From a list people open what stands in it. */
const BEHIND: Record<string, string> = { collection: 'item', 'tab:Pages': 'page' };

/** The files of `screens` that this page has not loaded, each once. */
export function missing(all: Screens, screens: string[], has: (url: string) => boolean): string[] {
  const files = screens.flatMap((screen) => [...(all[screen]?.scripts ?? []), ...(all[screen]?.styles ?? [])]);
  return [...new Set(files)].filter((url) => !has(url));
}

async function fetchAhead(menu: string[], here: string): Promise<void> {
  // Each language has its own list.
  const answer = await fetch(import.meta.env.BASE_URL + 'screens.json');
  if (!answer.ok) return;
  const version = answer.headers.get('etag') ?? '';
  const last = stored(HAS) as { version: string; screens: string[] } | null;
  const had = version && last?.version === version && Array.isArray(last.screens) ? last.screens : [];
  const wanted = [...new Set([...menu.map(screenOf), ...(BEHIND[here] ? [BEHIND[here]] : [])])].filter((screen) => !had.includes(screen));
  if (!wanted.length) return;
  const loaded = new Set(performance.getEntriesByType('resource').map(({ name }) => new URL(name).pathname));
  const files = missing(await answer.json(), wanted, (url) => loaded.has(url));
  // With the version of the first page (editor_assets.rs), as an import has it.
  const at = (url: string) => import.meta.resolve?.(url) ?? url;
  const lane = async () => {
    for (let url = files.shift(); url; url = files.shift()) await (await fetch(at(url), { priority: 'low' })).arrayBuffer();
  };
  await Promise.all(Array.from({ length: LANES }, lane));
  store(HAS, { version, screens: [...had, ...wanted] });
}

/** `menu`: the addresses behind its entries. `search`: where somebody is. */
export function ahead(menu: string[], search: string): () => void {
  if (import.meta.env.DEV || (navigator as Navigator & { connection?: { saveData?: boolean } }).connection?.saveData) return () => {};
  // Not at once: what stands on the screen may still ask for something.
  const timer = setTimeout(() => void fetchAhead(menu, screenOf(search)).catch(() => {}), 400);
  return () => clearTimeout(timer);
}
