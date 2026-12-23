import { expect, it } from 'vitest';
import { onlyPart } from './site';

it('shows a part of a page without what stands around it', () => {
  const site = { css: 'a{}', before: [1], after: [2], extras: { start: '<nav></nav>', end: '<form></form>' }, collections: [3] };
  expect(onlyPart(site)).toEqual({ css: 'a{}', before: [], after: [], extras: null, collections: [3] });
  expect(onlyPart(null)).toBeNull();
});
