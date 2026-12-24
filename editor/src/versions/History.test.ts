import { expect, it } from 'vitest';
import { shortDay } from '../ui/time';
import { byDay, type VersionRow } from './History';

it('puts the versions of a day together, newest first', () => {
  const noon = new Date(2027, 2, 20, 12).getTime(), hour = 36e5;
  const rows = [1, 3, 25, 49, 50].map((ago, i): VersionRow => ({ id: `${i}`, name: '', kind: 'published', author: null, created_at: noon - ago * hour }));
  const days = byDay(rows, noon);
  expect(days.map(({ day, rows }) => [day, rows.length])).toEqual([['Today', 2], ['Yesterday', 1], [shortDay(noon - 49 * hour, noon), 2]]);
});
