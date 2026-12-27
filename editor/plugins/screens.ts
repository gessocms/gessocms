/**
 * What each screen of the editor loads. The build writes `screens.json` from it, with the names
 * the files have in this build. The server puts what the address asks for into the first HTML
 * (editor_assets.rs), so a browser asks for all of it at once and not for one file after the other,
 * and the menu fetches what is likely next while nobody waits (src/pages/ahead.ts).
 */

/** Files that somebody who signed in loads outside of a page, whichever screen it is. */
const WORKSPACE = ['dashboard', 'library', 'live'];
const WHO = '/api/auth/status';
const AROUND = [WHO, '/api/auth/account', '/api/editor/sites'];

interface Screen {
  /** Entries of the build, in the order they run. */
  loads: string[];
  /** What it asks the server for at once. Every one of them has to be read, or it was asked for nothing. `{id}` is the one of the address. */
  asks: string[];
}
const inside = (...loads: string[]): Screen => ({ loads: [...WORKSPACE, ...loads], asks: AROUND });

/** The key is what the server makes of the address: `?page=…`, `?item=…`, `?collection=…` and `?tab=…`. */
export const SCREENS: Record<string, Screen> = {
  signin: { loads: ['signin'], asks: [WHO] },
  page: { loads: ['pages', 'canvas', 'edit', 'move', 'saves', 'live', 'quick', 'contentFields'], asks: [WHO, '/api/editor/pages/{id}'] },
  item: { loads: [...WORKSPACE, 'collections', 'item', 'richtext'], asks: [...AROUND, '/api/editor/items/{id}'] },
  collection: inside('collections', 'items'),
  other: inside(),
  'tab:Overview': inside('home', 'start', 'zoneOffer'),
  'tab:Pages': inside(),
  'tab:Media': inside('media'),
  'tab:Collections': inside('collections'),
  'tab:Calendar': inside('calendar'),
  'tab:Forms': inside('forms'),
  'tab:Themes': inside('appearance', 'look'),
  'tab:Navigation': inside('appearance'),
  'tab:Site settings': inside('site', 'details', 'deploy', 'host'),
  'tab:Team': inside('team'),
  'tab:Account': inside('account'),
};
