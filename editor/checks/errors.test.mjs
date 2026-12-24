import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, it } from 'vitest';
import { sources, SRC } from '../scripts/texts.mjs';

/** `cause.message` taken as it is, wherever it came from. */
const RAW = [
  /as Error\)\.message/,
  /\b(\w+) instanceof Error\b[^:]*\?\s*\1\.message/,
  /\b(\w+)(?::[^)=]*)?\)? => \(?[\w.]+\((?:\{[^}]*)?\1\.message/,
  // By name, with messageOf only for a cause that has no words at all.
  /['"]message['"][)\]]\s*(?:\|\||\?\?)\s*messageOf/,
];
/** Errors of the editor: their words are for people. */
const OURS = /instanceof (?:Explained|Refused|RequestError|MediaInUseError|UndoBlocked)\b/;

/** Lines that read the words of what was caught, without asking whether they are ours. */
function caught(text) {
  const names = new Set([...text.matchAll(/\bcatch \((\w+)|\.catch\(\(?(\w+)|\b(e|err|error|cause|reason): unknown\b/g)].map((m) => m[1] ?? m[2] ?? m[3]));
  const lines = text.split('\n');
  return lines.flatMap((line, i) => [...line.matchAll(/\b(\w+)\??\.message\b(?! ===? ')/g)]
    .filter(([, name]) => names.has(name) && !OURS.test(lines[i - 1] + line) && !line.includes(`.test(${name}.message)`))
    .map(() => i + 1));
}

it('says in words of the editor that the server did not answer', () => {
  // The browser says “Failed to fetch” there, or something else in every one of them.
  const found = [];
  for (const file of sources()) {
    if (file === 'api/message.ts') continue;
    const text = readFileSync(join(SRC, file), 'utf8');
    text.split('\n').forEach((line, i) => {
      if (RAW.some((raw) => raw.test(line))) found.push(`${file}:${i + 1}`);
    });
    found.push(...caught(text).map((line) => `${file}:${line}`));
  }
  expect(found, 'Use messageOf from api/message.').toEqual([]);
});

it('knows the ways in which the words of the browser got through', () => {
  const raw = (line) => RAW.some((it) => it.test(line)) || caught(line).length > 0;
  for (const line of [
    "const message = text('message') || messageOf(cause);",
    "const message = cause['message'] ?? messageOf(cause);",
    'load().catch((cause) => setError(cause.message));',
    'try { save(); } catch (e) { say(e.message); }',
    'setError(cause instanceof Error ? cause.message : fallback);',
  ]) expect(raw(line), line).toBe(true);
  for (const line of [
    'try { save(); } catch (e) { say(e instanceof Explained ? e.message : other); }',
    "try { save(); } catch (e) { if (e.message === '429') wait(); }",
    'load().catch((cause) => setError(messageOf(cause)));',
  ]) expect(raw(line), line).toBe(false);
});
