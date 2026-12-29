// The editor in Portuguese and Spanish.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { changeLanguage, checkLanguages, offerLanguage, savedNote } from '../support/languages.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

function browser() {
  const live = surfaceOf(engine)?.context().browser();
  if (!live) throw new Error('no live browser');
  return live;
}

test('the language is chosen in the account, holds for what the server says, and for the tools in the page', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const { refused, changed, ...steps } = await changeLanguage(browser(), BIN);
  expect(steps).toEqual({ lang: 'pt-BR', others: [], canvas: 200, back: 'en', errors: [] });
  expect(refused).toEqual([409, expect.stringContaining('já é o endereço de')]);
  expect(changed).toBe(1);
});

test('the editor opens in the language of the browser, and the sign-in page offers it to whoever chose another', { timeout: 60_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await offerLanguage(browser(), BIN)).toEqual({ first: 'es', none: [], before: 'en', after: 'es', offers: [] });
});

test('the saved note never stands over the buttons of the bar', { timeout: 60_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await savedNote(browser(), BIN)).toEqual([]);
});

test('no screen cuts off a text in Portuguese or Spanish', { timeout: 300_000 }, async ({ app }) => {
  await app.open('/healthz');
  const { opened, problems } = await checkLanguages(browser(), BIN);
  expect(opened).toBeGreaterThan(80);
  expect(problems).toEqual([]);
});
