import { expect, it } from 'vitest';
import { ago } from './Overview';

it('counts back a month at most, and gives a date for anything older', () => {
  const now = new Date(2026, 11, 23, 12).getTime(), day = 86_400_000;
  expect(ago(now - 5 * 60_000, now)).toBe('5 min ago');
  expect(ago(now - day, now)).toBe('1 day ago');
  expect(ago(now - 29 * day, now)).toBe('29 days ago');
  expect(ago(now - 45 * day, now)).toMatch(/Nov/);
  expect(ago(now - 1008 * day, now)).toMatch(/2024/);
});
