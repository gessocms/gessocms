// @vitest-environment jsdom
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, it } from 'vitest';

const src = join(import.meta.dirname, '../src');
const files = readdirSync(src, { recursive: true });
const read = (end) => files.filter((file) => file.endsWith(end)).map((file) => [file, readFileSync(join(src, file), 'utf8')]);

it('leaves the tabs of every screen in the colours of all tabs', () => {
  const screens = new Set(read('.tsx').flatMap(([, code]) => [...code.matchAll(/<Screen [^>]*class="([^"]+)"/g)].map(([, name]) => name)));
  expect(screens.size).toBeGreaterThan(10);
  const rules = read('.css').filter(([file]) => !file.endsWith('frame.css')).flatMap(([file, css]) =>
    [...css.replace(/\/\*[\s\S]*?\*\//g, '').matchAll(/([^{}]+)\{([^{}]*)\}/g)]
      .filter(([, selector, says]) => !selector.trim().startsWith('@') && /(^|[;\s])color:/.test(says))
      .map(([, selector]) => [file, selector.trim()]));
  const found = [...screens].flatMap((name) => {
    document.body.innerHTML = `<div class="workspace"><main><section class="screen ${name}"><nav class="parts"><a href="?tab=x">X</a></nav></section></main></div>`;
    return rules.filter(([, selector]) => document.querySelector('a').matches(selector)).map((rule) => rule.join(': '));
  });
  expect([...new Set(found)]).toEqual([]);
});
