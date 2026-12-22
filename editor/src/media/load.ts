/** The library, loaded as `assets/media.js` the first time somebody needs it. */
export function loadMediaPicker(): Promise<typeof import('./MediaPicker')> {
  const url = './media.js';
  return import.meta.env.DEV ? import('./MediaPicker') : import(/* @vite-ignore */ url);
}
