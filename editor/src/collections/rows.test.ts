import { expect, test } from 'vitest';
import { shiftIn } from './rows';

const blocks = () => new Map([[0, ['a', 'b', 'c']], [1, ['d', 'e', 'f']], [3, ['j', 'k']]]);
const read = (all: Map<number, string[]>) => [...all.values()].flat().join('');

test('a row moves within a block and across blocks', () => {
  for (const [from, to, wanted] of [[0, 2, 'bcadefjk'], [2, 0, 'cabdefjk'], [1, 4, 'acdebfjk'], [5, 0, 'fabcdejk'], [3, 2, 'abdcefjk']] as const) {
    const all = blocks();
    expect(shiftIn(all, from, to, 3)).toBe(true);
    expect(read(all)).toBe(wanted);
  }
});

test('nothing moves over rows that are not loaded', () => {
  const all = blocks();
  expect(shiftIn(all, 4, 10, 3)).toBe(false);
  expect(read(all)).toBe('abcdefjk');
});
