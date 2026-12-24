import { expect, it } from 'vitest';
import { usedOn } from './uses';

const nowhere = { pages: 0, templates: 0, header: false, footer: false };

it('says where a shared part is seen', () => {
  expect(usedOn(nowhere)).toBe('Not used yet');
  expect(usedOn({ ...nowhere, pages: 1 })).toBe('Used on 1 page');
  expect(usedOn({ ...nowhere, pages: 4, templates: 2, footer: true })).toBe('At the bottom of every page · Used on 4 pages · Used in 2 post layouts');
});
