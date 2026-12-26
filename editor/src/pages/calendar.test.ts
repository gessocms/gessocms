import { expect, it, vi } from 'vitest';
import { dayIn, onDay, plans, startIn, weekStart } from './Calendar';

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

it('begins the week as people do where the dates are from', () => {
  expect(['es-ES', 'de', 'en-GB', 'fr'].map(weekStart)).toEqual([1, 1, 1, 1]);
  expect(['en-US', 'pt-BR', 'es-MX'].map(weekStart)).toEqual([0, 0, 0]);
  expect(weekStart('not a language')).toBe(1);
  // A browser that does not know it.
  class Plain extends Intl.Locale {}
  for (const name of ['getWeekInfo', 'weekInfo']) Object.defineProperty(Plain.prototype, name, { value: undefined });
  vi.stubGlobal('Intl', { ...Intl, Locale: Plain });
  expect(['es', 'pt', 'en-US', 'de'].map(weekStart)).toEqual([1, 0, 0, 1]);
  vi.unstubAllGlobals();
});

it('keeps the time on the clock when something goes to another day, over a change of clocks', () => {
  const nine = Date.parse('2027-03-26T08:00:00Z');
  expect(Date.parse(onDay('Europe/Berlin', nine, Date.UTC(2027, 2, 29)))).toBe(Date.parse('2027-03-29T07:00:00Z'));
  // Late in the evening on the site is the next day in UTC.
  const late = Date.parse('2027-06-02T02:30:00Z');
  expect(Date.parse(onDay('America/New_York', late, Date.UTC(2027, 5, 9)))).toBe(Date.parse('2027-06-10T02:30:00Z'));
});

it('shows a change for many locations on the days it begins and ends', () => {
  const [begins, ends] = [Date.parse('2027-03-01T08:00:00Z'), Date.parse('2027-03-08T08:00:00Z')];
  const found = plans({ schedules: [], approvals: [], many: [{ id: 'c', title: 'Easter hours', what: 'end', at: ends }, { id: 'c', title: 'Easter hours', what: 'start', at: begins }] });
  expect(found.map(({ title, at, says, waits }) => [title, at, says, waits])).toEqual([
    ['Easter hours', begins, 'A change for many begins', false],
    ['Easter hours', ends, 'A change for many ends', false],
  ]);
});
