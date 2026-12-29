// Two people in one text. Nothing that one of them wrote goes missing without somebody choosing so.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { bringBack, followReview, publishAfterReview, typeAtOnce, writeAfterPlan, writeOnPage, writeTogether } from '../support/together.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

const live = () => {
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  return browser;
};
const ASIDE = 'Not chosen when two people changed the same';

for (const [choice, chosen] of [['Keep mine', 'Second. Bea says ten.'], ['Use theirs', 'Second. The owner says nine.']] as const) {
  test(`two people write in one article, and ${choice} decides only about the paragraph both changed`, { timeout: 120_000 }, async ({ app }) => {
    await app.open('/healthz');
    const seen = await writeTogether(live(), BIN, undefined, choice);
    const beside = ['First. From Bea.', 'Second.', 'Third. From the owner.'];
    const back = ['First. From Bea. Offline.', 'Second.', 'Third. From the owner. Meanwhile.', 'Fourth.'];
    const after = ['First. From Bea. Offline.', chosen, 'Third. From the owner. Meanwhile.', 'Fourth. And this stays.'];
    expect(seen).toMatchObject({ beside: [beside, beside], asked: 0, back: [back, back], after: [after, after] });
    expect(seen.versions.map((one) => one.name)).toEqual([ASIDE]);
    expect(seen.stored).toBe(after.map((line) => `<p>${line}</p>`).join(''));
  });
}

test('whoever was not chosen hears of it on a phone and takes their words back', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const seen = await bringBack(live(), BIN);
  expect(seen).toMatchObject({ bar: [[], [], []], here: 'Also here: Bea Second', reads: ['First. The owner says one.', 'Second. The owner says nine.'], decided: [expect.any(String), 'Bea Second'] });
  expect(seen.told).toContain('Bea Second kept their own version');
  expect(seen.heard).toContain('kept their own version');
});

test('two people type at once in one article, and every word is stored', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await typeAtOnce(live(), BIN)).toMatchObject({ missing: [], asked: 0 });
});

test('two people write in one text of a page', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const text = ['One. From Bea. More.', 'Two. Bea says ten.', 'Three. From the owner.'];
  expect(await writeOnPage(live(), BIN)).toEqual({ reads: [text, text], versions: [ASIDE] });
});

test('a review and a plan move on while both people look at the post', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await followReview(live(), BIN)).toEqual({
    clear: true,
    told: ['Changes asked for · by Parity · “Say on which days.”\nOpen the review', 'Send for review'],
    second: ['Since your last look', 'You asked for changes: Say on which days.', ' on Fridays'],
    online: 'View',
  });
});

test('an owner publishes what changed after its approval, where the site asks for none', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  expect(await publishAfterReview(live(), BIN)).toEqual({
    button: 'Publish',
    note: 'This was changed after its review. Send it for review once more, or publish it as it is.',
  });
});

test('a planned post takes the version of now for the same time, and Home names what came after it', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const seen = await writeAfterPlan(live(), BIN);
  expect(seen).toMatchObject({ before: [0, 0], current: true, publish_at: '2099-05-04T09:00:00.000Z', named: 1 });
  expect(seen.warned).toContain('without what changed since');
});
