import { expect, it } from 'vitest';
import { shortDay } from '../ui/time';
import { beforeIt, byDay, titleOf, type VersionRow } from './History';

it('puts the versions of a day together, newest first', () => {
  const noon = new Date(2027, 2, 20, 12).getTime(), hour = 36e5;
  const rows = [1, 3, 25, 49, 50].map((ago, i): VersionRow => ({ id: `${i}`, name: '', kind: 'published', author: null, created_at: noon - ago * hour }));
  const days = byDay(rows, noon);
  expect(days.map(({ day, rows }) => [day, rows.length])).toEqual([['Today', 2], ['Yesterday', 1], [shortDay(noon - 49 * hour, noon), 2]]);
});

it('tells a version that was put back from one that was published', () => {
  const row: VersionRow = { id: 'a', name: '', kind: 'published', author: null, created_at: 0 };
  expect(titleOf(row)).toBe('Published');
  expect(titleOf({ ...row, put_back: true })).toBe('Put back online');
  expect(titleOf({ ...row, name: 'Before the fair', put_back: true })).toBe('Before the fair');
});

it('compares what went online with what was online before it, not with a copy of the draft', () => {
  const list = (['safety', 'published', 'safety', 'published', 'named'] as const).map((kind, i): VersionRow => ({ id: `${i}`, name: '', kind, author: null, created_at: -i }));
  expect(list.map((row) => beforeIt(list, row)?.id)).toEqual(['1', '3', '3', '4', undefined]);
});
