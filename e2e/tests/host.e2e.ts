// Moving a site to an empty server and back, a forgotten password, a helper who comes for an hour, and a closed site.
// Each on servers of its own, with the binary in GESSO_BIN or target/debug/gesso.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { moveAndBack, restoreHere, runAServer } from '../support/host.ts';
import { withServer } from '../support/parity.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN = process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

const theBrowser = () => {
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  return browser;
};

test('a site moves to an empty server and back with its pictures, passwords and keys', { timeout: 240_000 }, async ({ app }) => {
  await app.open('/healthz');
  const { before, there, back, said, passkey, emptied, errors } = await moveAndBack(theBrowser(), BIN);
  expect(before.bytes.startsWith('200 ')).toBe(true);
  expect(before.media.length).toBe(1);
  expect(before.keys).toEqual(['Key of Olga']);
  expect(there).toEqual(before);
  expect(back).toEqual(before);
  expect(said).toContain('Passwords keep working.');
  expect(passkey).toBe(true);
  expect(emptied).toEqual({ setupRequired: true, picture: 404 });
  expect(errors).toEqual([]);
});

test('an owner restores a backup in the browser, and what was there before it', { timeout: 240_000 }, async ({ app }) => {
  await app.open('/healthz');
  const { pages, said, refused, errors } = await withServer(BIN, (base) => restoreHere(theBrowser(), base));
  expect(pages).toEqual([['/', '/later'], ['/'], ['/', '/later']]);
  expect(said).toContain('Before that, Gesso makes a backup of the site as it is now.');
  expect(refused).toContain('is not right. Nothing was changed.');
  expect(errors).toEqual([]);
});

test('a forgotten password, access for support and a closed site', { timeout: 240_000 }, async ({ app }) => {
  await app.open('/healthz');
  const found = await runAServer(theBrowser(), BIN);
  // Nobody learns from the page who has an account, and only who has one gets a mail.
  expect(found.told[0]).toBe(found.told[1]);
  expect(found.mails).toBe(1);
  expect(found.about).toContain('AGPL-3.0');
  expect(found.menu.some((name) => name.includes('Settings'))).toBe(false);
  expect(found.refused).toBe(403);
  expect(found.did).toContain('Support looked at Home');
  expect(found.did).not.toContain('Backups');
  expect(found.ended).toBe(true);
  expect(found.closed.visitors).toBe(503);
  expect(found.closed.refused).toContain('read_only');
  expect(found.closed.opened).toBe(200);
  expect(found.errors).toEqual([]);
});
