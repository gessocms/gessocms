import { expect, it } from 'vitest';
import { onlyPart } from './site';

it('shows a part of a page in the styles of the site, without what stands around it', () => {
  const site = { root: {}, before: [1], after: [2], extras: { start: '<nav></nav>', end: '<form></form>', css: '.b-main{}', parts: 'details{}' }, collections: [3] };
  expect(onlyPart(site)).toEqual({ root: {}, before: [], after: [], extras: { css: '.b-main{}', parts: 'details{}' }, collections: [3] });
  expect(onlyPart({ before: [1], extras: null })?.extras).toBeNull();
  expect(onlyPart(null)).toBeNull();
});
