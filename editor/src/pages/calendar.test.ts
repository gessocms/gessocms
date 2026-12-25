import { expect, it } from 'vitest';
import { dayIn, onDay, startIn } from './Calendar';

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

it('keeps the time on the clock when something goes to another day, over a change of clocks', () => {
  const nine = Date.parse('2027-03-26T08:00:00Z');
  expect(Date.parse(onDay('Europe/Berlin', nine, Date.UTC(2027, 2, 29)))).toBe(Date.parse('2027-03-29T07:00:00Z'));
  // Late in the evening on the site is the next day in UTC.
  const late = Date.parse('2027-06-02T02:30:00Z');
  expect(Date.parse(onDay('America/New_York', late, Date.UTC(2027, 5, 9)))).toBe(Date.parse('2027-06-10T02:30:00Z'));
});
