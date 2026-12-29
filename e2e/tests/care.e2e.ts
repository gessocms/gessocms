// The ways from one's own computer to visitors, and the backups that Gesso makes by itself.
// On a server of its own, with the binary in GESSO_BIN or target/debug/gesso.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { care } from '../support/care.ts';
import { engine } from '../support/engine.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN = process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

test('an owner finds the way online without a server, and backups are on from the start', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  const { ways, said, back, at, night, errors } = await care(browser, BIN);
  // The one that needs no server comes first, and says what it cannot do.
  expect(ways).toEqual(['Without a server', 'On a server']);
  expect(said).toContain('Forms, counted visits and preview links do not work for others.');
  expect(back).toBe(true);
  expect(at).toBe('Deploy');
  expect(night).toEqual({ first: true, then: false });
  expect(errors).toEqual([]);
});
