// The manager of one branch writes on the pages of that branch, and on nothing else.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { manageOneBranch } from '../support/own-roles.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

test('an owner makes a role for one branch, and shares the AI key of the team with it', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  const found = await manageOneBranch(browser, BIN);
  expect(found.wrong).toEqual([]);
  expect(found.settings).toBe(true);
  expect(found.promised).toContain('with the role Branch manager');
  expect(found.menu.slice(0, -1)).toEqual(['Home', 'Pages', 'Media']);
  expect(found.listed).toEqual(['contact', 'contact/porto']);
  expect(found.refused).toBe('This is outside the part of the site you work on.');
  expect(found.said).toContain('This page is outside the part of the site you work on.');
  expect(found.readBack).toBe(false);
  expect(found.left).toContain('of 20');
});
