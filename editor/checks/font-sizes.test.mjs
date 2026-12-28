// Text grows with the size that somebody chose in the browser. A size in px does not.
import { expect, test } from 'vitest';
import { readdirSync, readFileSync } from 'node:fs';
import { join, relative } from 'node:path';

const SRC = new URL('../src', import.meta.url).pathname;
/** Letters that are a drawing and not read: the covers of two starters. */
const DRAWN = ['.cover-article', '.cover-landing'];

test('every font size and line of the editor is in rem', () => {
  const found = [];
  for (const file of readdirSync(SRC, { recursive: true, encoding: 'utf8' }).filter((name) => name.endsWith('.css'))) {
    const css = readFileSync(join(SRC, file), 'utf8').replace(/\/\*[^]*?\*\//g, '');
    for (const [, selector, body] of css.matchAll(/([^{};]+)\{([^{}]*)\}/g)) {
      const sizes = body.match(/(?<![\w-])(?:font(?:-size)?|line-height)\s*:[^;]*\dpx[^;]*/g) ?? [];
      if (sizes.length && !DRAWN.some((name) => selector.includes(name))) found.push(`${relative(SRC, join(SRC, file))}: ${selector.trim()} { ${sizes.join('; ')} }`);
    }
  }
  expect(found).toEqual([]);
});
