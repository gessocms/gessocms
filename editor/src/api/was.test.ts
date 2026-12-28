import { expect, it } from 'vitest';
import { beforeOf, joinWas, wasOf } from './was';

it('says what an edit replaced, and gives the text before it back', () => {
  expect(wasOf('<p>One</p><p>Two</p>', '<p>One!</p><p>Two</p>')).toEqual({ start: 6, end: 14, text: '' });
  for (const [before, now] of [['', 'a'], ['a', ''], ['aaa', 'aa'], ['aa', 'aaa'], ['abab', 'ab'], ['x', 'y'], ['a😀b', 'a😁b'], ['😀', '😀😀'], ['a\ud83d', 'a😀']]) {
    const was = wasOf(before!, now!)!;
    expect(beforeOf(was, now!)).toBe(before);
    expect(/[\ud800-\udbff]$/.test(now!.slice(0, was.start)), now).toBe(false);
  }
});

it('joins two edits to one', () => {
  const first = wasOf('one two', 'one 2');
  expect(beforeOf(joinWas(first, 'one 2', '1 2')!, '1 2')).toBe('one two');
});

it('leaves out what is as long as a new text', () => {
  expect(wasOf('x'.repeat(70_000), 'y')).toBeUndefined();
});
