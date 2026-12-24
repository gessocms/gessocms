import { expect, it } from 'vitest';
import { dayIn, startIn } from './Calendar';

it('puts a moment on the day of the site, not of this device', () => {
  const late = Date.parse('2027-03-31T23:30:00Z');
  expect(dayIn('Europe/Lisbon', late)).toBe(Date.UTC(2027, 3, 1));
  expect(dayIn('America/New_York', late)).toBe(Date.UTC(2027, 2, 31));
});

it('begins and ends a month on the clocks of the site, over a change of clocks', () => {
  const [first, end] = [Date.UTC(2027, 2, 1), Date.UTC(2027, 3, 1)].map((day) => startIn('Europe/Berlin', day));
  expect(new Date(first!).toISOString()).toBe('2027-02-28T23:00:00.000Z');
  expect(new Date(end!).toISOString()).toBe('2027-03-31T22:00:00.000Z');
});
