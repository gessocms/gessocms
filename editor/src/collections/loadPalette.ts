/** The command palette, which comes with its own file. */
export function loadPalette(): Promise<typeof import('./Palette')> {
  const url = './palette.js';
  return import.meta.env.DEV ? import('./Palette') : import(/* @vite-ignore */ url);
}
