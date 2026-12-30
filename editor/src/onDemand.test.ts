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

// While the editor is developed the source is loaded, and the file of that entry once it is built. Both have
// to be the same module: './metadata.js' was built from Google.tsx, and Seo.tsx looked for what is in Metadata.tsx.
it('loads the same module when it is built', () => {
  const config = Object.values(import.meta.glob<string>('../vite.config.ts', { query: '?raw', import: 'default', eager: true }))[0]!;
  const entries = new Map([...config.matchAll(/^ {2}(\w+): '(src\/[^']+)\.tsx?',$/gm)].map(([, name, source]) => [name!, source!]));
  expect(entries.size).toBeGreaterThan(100);
  let seen = 0;
  const wrong = Object.entries(sources).flatMap(([path, text]) =>
    path.includes('.test.') ? [] : [...text.matchAll(/const url = '\.\/(\w+)\.js';\s([^;]*?import\('([^']+)'\)[^;]*;)/g)].flatMap(([, name, , from]) => {
      const source = new URL(from!, 'file:///src/' + path.slice(2)).pathname.slice(1);
      seen++;
      return entries.get(name!) === source || name === 'answers' ? [] : [`${path}: ${name}.js is ${entries.get(name!)}, not ${source}`];
    }));
  expect(seen).toBeGreaterThan(100);
  expect(wrong).toEqual([]);
});
