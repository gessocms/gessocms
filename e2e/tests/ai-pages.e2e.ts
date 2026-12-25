// Ten pages in the style of AI builders are imported and published, and look like themselves at three widths. The pages are
// written for this test. What no import can keep has a limit of its own below, with the reason.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { importAiPages, WIDTHS } from '../support/ai-pages.ts';
import { engine } from '../support/engine.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN = process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

/** Percent of words that may be lost, and of the kept ones that have to look and stand as they did. */
const LIMITS: Record<string, { lost: number; alike: number; place: number }> = {
  // Letters filled with a gradient have one color, and the fields of a form wait for a form.
  agency: { lost: 3, alike: 85, place: 80 },
  // The same with a form. A table has its own spacing and no columns that are lined up on the right.
  restaurant: { lost: 8, alike: 75, place: 45 },
};

/** Pages without a box that is empty, which the canvas holds open for somebody to fill it. */
const WHOLE = ['bakery', 'fitness', 'photographer', 'portfolio', 'studio'];

test('pages made by AI builders keep their words and their look', { timeout: 300_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  const { app: shell, ...pages } = await importAiPages(browser, BIN);
  // Nothing stands on it until its script has run.
  expect(shell.status).toBe(422);
  expect(shell.message).toContain('empty until a program writes them');
  expect(Object.keys(pages)).toHaveLength(9);
  const problems: string[] = [];
  for (const [name, { losses, canvas }] of Object.entries(pages)) {
    if (WHOLE.includes(name)) problems.push(...canvas);
    const limit = LIMITS[name] ?? { lost: 0, alike: 88, place: 90 };
    for (const width of WIDTHS) {
      for (const found of losses[width]) {
        const { lost, extra, size, weight, color, back, place, wide } = found;
        const fits = lost <= limit.lost && extra === 0 && Math.min(size, weight, color, back) >= limit.alike && place >= limit.place && wide === 0;
        if (!fits) problems.push(`${name} at ${width}: ${JSON.stringify(found)}`);
      }
    }
  }
  expect(problems).toEqual([]);
});
