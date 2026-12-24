// A contributor writes on a designed page. Its look stays as it is.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { writeWithoutDesign } from '../support/design-rights.ts';
import { engine } from '../support/engine.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

test('somebody who may not design adds words, and a look is refused without stopping the work', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  expect(await writeWithoutDesign(browser, BIN)).toEqual({
    offered: ['Heading', 'Text', 'Button', 'Picture', 'Opening'],
    added: true,
    mine: 1,
    refused: 'The server refused this edit: Only people who may change the design can change how this looks: Section “Who writes here”.',
    goesOn: true,
    kept: true,
  });
});
