import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, it } from 'vitest';
import { sources, SRC } from '../scripts/texts.mjs';

/** `cause.message` taken as it is, wherever it came from. */
const RAW = [
  /as Error\)\.message/,
  /\b(\w+) instanceof Error\b[^:]*\?\s*\1\.message/,
  /\b(\w+)(?::[^)=]*)?\)? => \(?[\w.]+\((?:\{[^}]*)?\1\.message/,
];

it('says in words of the editor that the server did not answer', () => {
  // The browser says “Failed to fetch” there, or something else in every one of them.
  const found = [];
  for (const file of sources()) {
    if (file === 'api/message.ts') continue;
    readFileSync(join(SRC, file), 'utf8').split('\n').forEach((line, i) => {
      if (RAW.some((raw) => raw.test(line))) found.push(`${file}:${i + 1}`);
    });
  }
  expect(found, 'Use messageOf from api/message.').toEqual([]);
});
