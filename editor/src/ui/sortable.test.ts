import { expect, it } from 'vitest';
import { dropPlace, moved } from './sortable';

it('puts a dragged row where it was let go', () => {
  const middles = [10, 30, 50, 70];
  expect(dropPlace(middles, 1, 30)).toBe(1);
  expect(dropPlace(middles, 1, 5)).toBe(0);
  expect(dropPlace(middles, 1, 55)).toBe(2);
  expect(dropPlace(middles, 1, 500)).toBe(3);
  expect(dropPlace(middles, 3, 0)).toBe(0);
  expect(moved(['a', 'b', 'c', 'd'], 1, 3)).toEqual(['a', 'c', 'd', 'b']);
  expect(moved(['a', 'b', 'c', 'd'], 3, 0)).toEqual(['d', 'a', 'b', 'c']);
});
