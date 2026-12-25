/** The look of the editor itself: light, dark, or as the device has it. Kept on this device. */
export type Theme = 'light' | 'dark' | 'system';
export const KEY = 'gesso.theme';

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
