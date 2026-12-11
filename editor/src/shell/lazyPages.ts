type Pages = typeof import('../pages/entry');

/**
 * Page actions live in assets/pages.js and load the first time Publish or New
 * is used. Vite dev has no such file, so it imports the source.
 */
export function loadPages(): Promise<Pages> {
  const url = './pages.js';
  return import.meta.env.DEV ? import('../pages/entry') : import(/* @vite-ignore */ url);
}
