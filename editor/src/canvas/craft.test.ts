// @vitest-environment jsdom
import { expect, it } from 'vitest';
import type { Node } from '../state/types';
import { caught, columns, snapped, type Rect } from './craft';

const node = (id: string, children: Node[] = [], kind = 'container') => ({ id, kind, props: {}, children }) as unknown as Node;
const root = node('page', [node('s', [node('a', [], 'text'), node('b', [], 'text'), node('row', [node('x', [], 'text'), node('y', [], 'text')])]), node('t', [node('z', [], 'text')])], 'page');
const at: Record<string, Rect> = {
  s: { left: 0, top: 0, right: 400, bottom: 400 }, a: { left: 20, top: 20, right: 380, bottom: 60 }, b: { left: 20, top: 80, right: 380, bottom: 120 },
  row: { left: 20, top: 140, right: 380, bottom: 340 }, x: { left: 30, top: 160, right: 190, bottom: 320 }, y: { left: 210, top: 160, right: 370, bottom: 320 },
  t: { left: 0, top: 400, right: 400, bottom: 500 }, z: { left: 20, top: 420, right: 380, bottom: 460 },
};
const frame = (left: number, top: number, right: number, bottom: number) => caught(root, { left, top, right, bottom }, (id) => at[id]);

it('catches blocks beside each other, in the smallest box around the frame', () => {
  expect(frame(10, 30, 200, 100)).toEqual(['a', 'b']);
  expect(frame(100, 200, 300, 300)).toEqual(['x', 'y']);
  expect(frame(100, 100, 300, 300)).toEqual(['b', 'row']);
  expect(frame(100, 300, 300, 430)).toEqual(['s', 't']);
  expect(frame(5, 5, 10, 10)).toEqual([]);
});

it('takes a named value that is close, or an even step', () => {
  const snaps = [{ at: 16, value: 'var(--site-space-s)' }, { at: 24, value: 'var(--site-space-m)' }];
  expect(snapped(21, snaps, 5, 4)).toBe(snaps[1]);
  expect(snapped(33, snaps, 5, 4)).toEqual({ at: 32 });
});

it('moves the line between two columns in twelfths and leaves the others', () => {
  expect(columns([300, 300], 0, 200)).toEqual([4, 8]);
  expect(columns([200, 200, 200], 1, 300)).toEqual([4, 6, 2]);
  expect(columns([300, 300], 0, 0)).toEqual([1, 11]);
  expect(columns([300, 300], 0, 600)).toEqual([11, 1]);
  expect(columns([300, 300], 0, 210, true)).toEqual([4.2, 7.8]);
});
