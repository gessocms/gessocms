import { expect, it } from 'vitest';
import { sum } from './sum';

it('counts with the unit of the field, or one that is written', () => {
  expect(sum('24+8', 'px')).toBe('32px');
  expect(sum('100/3', '%')).toBe('33.333%');
  expect(sum('(16 + 8) * 2', 'px')).toBe('48px');
  expect(sum('2 * 1.5rem', 'px')).toBe('3rem');
  expect(sum('1,5 + 1', 'rem')).toBe('2.5rem');
  expect(sum('10 - 4 - 3', 'px')).toBe('3px');
  expect(sum('-8 + 4', 'px')).toBe('-4px');
  expect(sum('2rem', 'px')).toBe('2rem');
  expect(sum('1.2', '')).toBe('1.2');
});

it('goes on from what the field says now', () => {
  expect(sum('+8', 'px', '24px')).toBe('32px');
  expect(sum('*2', 'rem', '1.5rem')).toBe('3rem');
  expect(sum('/2', '%', '50%')).toBe('25%');
  expect(sum('+8', 'px')).toBeNull();
});

it('leaves what makes no sense alone', () => {
  for (const text of ['', '24+', '1rem+8px', '4px*4px', '10/0', '10/2px', '(4', '4)', 'four', '24 px px', 'alert(1)', '5 5']) expect(sum(text, 'px'), text).toBeNull();
});
