/** All settings, loaded the first time somebody asks for them. */
export function loadMore(): Promise<typeof import('./More')> {
  const url = './designMore.js';
  return import.meta.env.DEV ? import('./More') : import(/* @vite-ignore */ url);
}
