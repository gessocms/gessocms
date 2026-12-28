// A new post begins with its writer, ticked posts go into a release, and the calendar has what went online and what is wanted.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { letRead, planPosts } from '../support/planning.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

const live = () => {
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  return browser;
};

test('somebody writes, ticks and plans posts, and finds them in the calendar', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const seen = await planPosts(live(), BIN);
  expect(seen).toMatchObject({ begins: 0, release: true });
  expect(seen.said).toContain('2 are in Spring now.');
  expect(seen.said).toContain('Visitors see “Closed on Monday” as it is already.');
  expect(seen.today[0]).toContain('Market days Review wanted by this day');
  expect(seen.today.at(-1)).toMatch(/Closed on Monday .*Went online/);
});

test('an editor reads the messages once an owner says so', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await letRead(live(), BIN)).toEqual({ before: false, after: true });
});
