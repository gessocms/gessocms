import { expect, it } from 'vitest';

const sources = import.meta.glob<string>('./**/*.{ts,tsx}', { query: '?raw', import: 'default', eager: true });

// On macOS and Windows this form resolves './seo.js' to Seo.tsx, and the built
// editor then loads a TypeScript file that never runs.
it('loads on-demand entries by a plain path', () => {
  const asset = /new URL\(\s*['"`]\.{1,2}\/[^'"`]+['"`]\s*,\s*import\.meta\.url/;
  const code = Object.entries(sources).filter(([path]) => !path.includes('.test.'));
  expect(code.length).toBeGreaterThan(50);
  expect(code.filter(([, text]) => asset.test(text)).map(([path]) => path)).toEqual([]);
});
