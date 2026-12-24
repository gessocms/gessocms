// Setup, a wrong password, sign-in, two-step enrolment, reduced motion and a slow script, with the brush beside the form.
// Needs the editor embedded in the server, like the canvas test.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { brushJourney, SHAPE, TYPED } from '../support/brush.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

test('the brush hears that something happened, and never what was typed', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  const { setup, status, refused, entered, enrol, calm, late, turned, reset, errors } = await brushJourney(browser, BIN);

  // Setup: no site, so no shape. One pulse for each letter of the name and the email, none for the password.
  expect(setup[0]).toEqual(['start', { intro: true, secret: false }]);
  expect(setup.filter(([event]) => event === 'typed').length).toBe(TYPED[0].length + TYPED[1].length);
  expect(setup.filter(([event, on]) => event === 'secret' && on === true).length).toBe(1);
  // The name of the first site gives its brush a new shape with every letter. A space at the end is none.
  const shapes = setup.filter(([event]) => event === 'shape').map(([, code]) => code);
  expect(shapes.length).toBe(TYPED[4].replace(' ', '').length);
  expect(shapes.at(-1)).toBe(SHAPE);

  // Signed out: the shape of the site that nobody published, without its name.
  expect(status.brush).toBe(SHAPE);
  expect(JSON.stringify(status)).not.toContain('North');
  expect(refused.heard[0]).toEqual(['start', { code: SHAPE, intro: true, secret: false }]);
  // Still covering the dot while the answer is on its way, and after it.
  expect(refused.heard.slice(-2)).toEqual([['secret', true], ['refused']]);
  expect(refused.heard.filter(([event]) => event === 'start').length).toBe(1);
  expect(refused.message).toBe('Couldn’t sign in. Check your email and password.');
  expect(refused.focus).toBe('current-password');

  expect(entered.heard.filter(([event]) => event === 'done')).toEqual([['done', 'a function', 'a function']]);
  expect(entered.heard.filter(([event]) => event === 'start').length).toBe(1);
  // The last animation says itself that it is over. Nobody had to stop it.
  const last = entered.heard.map(([event]) => event).filter((event) => ['done', 'ended', 'stop'].includes(event));
  expect(last).toEqual(['done', 'ended', 'stop']);
  expect(entered.ms).toBeLessThan(600);
  // A double click on the button must not open what is still hidden below it.
  expect(entered.hit.length).toBeGreaterThan(0);
  expect(entered.hit.filter((tag) => tag && tag !== 'HTML')).toEqual([]);

  // The password field is gone with its screen, so the brush uncovers the dot again.
  expect(enrol.filter(([event]) => event === 'secret')).toEqual([['secret', true], ['secret', false]]);

  const told = JSON.stringify([setup, refused.heard, entered.heard, enrol]);
  for (const text of TYPED) expect(told).not.toContain(text);
  const allowed = ['start', 'typed', 'secret', 'refused', 'shape', 'done', 'ended', 'stop'];
  expect([...setup, ...entered.heard].filter(([event]) => !allowed.includes(event))).toEqual([]);

  // Reduced motion: the picture, no module, and nothing after the sign-in.
  // The stroke, the bristles, and the metal with the handle.
  expect(calm.lines).toBe(3);
  expect(calm.requests.filter((path) => path.endsWith('/brush.js'))).toEqual([]);
  expect(calm.pictureAfter).toBe(0);
  // A slow script, and reduced motion that is switched on and off again. The brush never comes in twice.
  expect(late).toEqual({ code: SHAPE, intro: false, secret: false });
  expect(turned).toEqual({ canvas: 0, again: ['start', { code: SHAPE, intro: false, secret: false }] });
  // A reset link leads to its own account, also when somebody else is signed in on this browser.
  expect(reset).toEqual({ email: true, workspace: 0, leaving: 0, told: 0, user: null });
  expect(errors).toEqual([]);
});
