import { expect, it } from 'vitest';
import { FILTERS, MOVES, readParts, split, writeParts } from './effects';
import { momentsOf, takenAt } from './controls';
import { takeOffOps, wearOps } from './apply';
import { fluid, inPixels, readFluid, sizeOf } from '../../look/fluid';
import type { Node } from '../../state';

it('leaves what is in brackets whole', () => {
  expect(split('0 1px 2px rgb(0 0 0 / 10%), inset 0 0 0 1px red', ',')).toEqual(['0 1px 2px rgb(0 0 0 / 10%)', 'inset 0 0 0 1px red']);
  expect(split('1px solid rgb(0 0 0 / 10%)', ' ')).toEqual(['1px', 'solid', 'rgb(0 0 0 / 10%)']);
});

it('reads and writes effects by their numbers, and leaves alone what says more', () => {
  expect(readParts('blur(4px) brightness(80%)', FILTERS)).toEqual({ blur: '4', brightness: '80' });
  expect(readParts('brightness(0.6)', FILTERS)).toEqual({ brightness: '60' });
  expect(readParts('sepia(1)', FILTERS)).toBeNull();
  expect(readParts('translate(4px, 2rem)', MOVES)).toBeNull();
  expect(writeParts({ translatey: '-4', rotate: '0', scale: '105' }, MOVES)).toBe('translateY(-4px) scale(105%)');
  expect(writeParts({ blur: 'x' }, FILTERS)).toBe('');
});

it('offers the moments that a block has, and what may change then', () => {
  const ids = (kind: string) => momentsOf(kind).map(([id]) => id);
  expect(ids('text')).toEqual(['hover', 'parent-hover']);
  expect(ids('button')).toEqual(['hover', 'focus', 'active', 'visited', 'current', 'parent-hover']);
  expect(ids('accordion')).toContain('open');
  expect([takenAt('')('width'), takenAt('hover:')('width'), takenAt('visited:')('opacity'), takenAt('dark:')('width'), takenAt('dark:hover:')('color')]).toEqual([true, false, false, false, true]);
});

it('wears several block styles, which win over what the block said itself', () => {
  const node = { id: 'a', kind: 'section', props: { classes: 'wide' }, style: { padding: '4px', 'padding-top': '2px', color: '#111111' }, children: [] } as unknown as Node;
  const card = { id: 'card', name: 'Card', style: { padding: '24px' }, builtIn: false, changed: false };
  expect(wearOps(node, card, true)).toEqual([
    { op: 'set', id: 'a', prop: 'classes', value: 'wide card' },
    { op: 'unset_style', id: 'a', prop: 'padding' },
    { op: 'unset_style', id: 'a', prop: 'padding-top' },
  ]);
  expect(takeOffOps(node, 'wide')).toEqual([{ op: 'unset', id: 'a', prop: 'classes' }]);
});

it('lets a size grow evenly from a phone to a computer', () => {
  const css = fluid(28, 56);
  expect(css).toBe('clamp(1.75rem, 0.98315rem + 3.146vw, 3.5rem)');
  expect(readFluid(css)).toEqual([28, 56]);
  expect(readFluid(fluid(40, 20))).toEqual([40, 20]);
  expect(readFluid('56px')).toBeNull();
  // As sites stored it before.
  expect(readFluid('clamp(28px, 15.73px + 3.146vw, 56px)')).toEqual([28, 56]);
});

it('shows a size of text in pixels and stores one that follows the text size of the reader', () => {
  expect(['1.0625rem', '17px', '2em', 'calc(1rem + 2vw)'].map(inPixels)).toEqual(['17px', '17px', '2em', 'calc(16px + 2vw)']);
  expect(['18px', '19.3px', '18', '1.5rem', 'calc(1px + 1vw)'].map(sizeOf)).toEqual(['1.125rem', '1.20625rem', '18', '1.5rem', 'calc(1px + 1vw)']);
  for (let px = 8; px < 200; px += 0.5) expect(inPixels(sizeOf(`${px}px`))).toBe(`${px}px`);
});
