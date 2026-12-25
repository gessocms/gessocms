import { expect, it } from 'vitest';
import { sinceText } from '../collections/model';
import { plainDay, shortDay } from './time';

it('names the year of a day that is not in this one', () => {
  const now = new Date(2026, 11, 23).getTime();
  const day = (year: number) => new Date(year, 0, 1, 12).getTime();
  expect(shortDay(day(2026), now)).not.toMatch(/20\d\d/);
  expect(shortDay(day(2023), now)).toContain('2023');
  expect(shortDay(new Date(day(2027)).toISOString(), now)).toContain('2027');
  expect(sinceText(day(2023), now)).toBe(shortDay(day(2023), now));
});

it('names a day of the calendar as it is written, wherever it is read', () => {
  const year = new Date().getFullYear();
  expect(plainDay(`${year}-05-04`)).toMatch(/4/);
  expect(plainDay(`${year}-05-04`)).not.toContain(String(year));
  expect(plainDay(`${year + 2}-05-04`)).toContain(String(year + 2));
});
