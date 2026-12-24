/** The look of the editor itself: light, dark, or as the device has it. Kept on this device. */
export type Theme = 'light' | 'dark' | 'system';
const KEY = 'gesso.theme';

export function savedTheme(): Theme {
  try {
    const saved = localStorage.getItem(KEY);
    if (saved === 'light' || saved === 'dark') return saved;
  } catch {
    // Storage can be turned off. The choice of the device still works.
  }
  return 'system';
}

/** Runs before the first paint. foundation.css does the rest. */
export function applyTheme(theme = savedTheme()): void {
  const { dataset } = document.documentElement;
  if (theme === 'system') delete dataset.theme;
  else dataset.theme = theme;
}

export function saveTheme(theme: Theme): void {
  applyTheme(theme);
  try {
    if (theme === 'system') localStorage.removeItem(KEY);
    else localStorage.setItem(KEY, theme);
  } catch {
    // It holds until the page is left, then.
  }
}

export const isDark = (): boolean =>
  (document.documentElement.dataset.theme ?? (globalThis.matchMedia?.('(prefers-color-scheme: dark)').matches ? 'dark' : 'light')) === 'dark';
