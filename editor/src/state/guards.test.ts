import { expect, it } from 'vitest';
import data from '../../../crates/gesso-core/src/css_reject.json';
import { isCssValue, isNode } from './guards';

const node = (style: object) => ({ id: 'a', kind: 'section', props: {}, style, children: [] });

// In the order they happen in the browser: patch.ts is no part of the first load.
it('opens no page with a style that loads something, before the list of styles is there', () => {
  for (const raw of data.reject) {
    expect(isCssValue(raw), raw).toBe(false);
    expect(isNode(node({ color: raw })), raw).toBe(false);
  }
  for (const [key, value] of data.accept) expect(isNode(node({ [key]: value })), key).toBe(true);
});

it('checks against the whole list as soon as something can be edited', async () => {
  expect(isNode(node({ nonsense: 'red' }))).toBe(true);
  await import('./patch');
  expect(isNode(node({ nonsense: 'red' }))).toBe(false);
  expect(isNode(node({ color: 'skew(1deg)' }))).toBe(false);
  expect(isNode(node({ color: 'red' }))).toBe(true);
  for (const raw of data.reject) expect(isCssValue(raw), raw).toBe(false);
});
