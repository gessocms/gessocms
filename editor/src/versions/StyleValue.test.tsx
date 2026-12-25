// @vitest-environment jsdom
import { render } from 'preact';
import { afterEach, expect, it, vi } from 'vitest';
import type { Names } from '../look/names';
import { StyleValue } from './StyleValue';

const none = { type: [], space: [], radius: [], shadow: [], width: [], font: [], weight: [], line: [], gradient: [] };
const names = { ...none, colors: [{ id: 'accent', name: 'Accent', value: '#aa5522', css: 'var(--site-accent)' }] } as unknown as Names;
const box = document.createElement('div');
const drawn = (value: string, known?: Names) => {
  render(<StyleValue value={value} names={known} />, box);
  return [box.textContent!.trim(), box.querySelector<HTMLElement>('.style-color')?.style.background];
};
afterEach(() => render(null, box));

it('says what the site calls a value, with a look at a color', () => {
  vi.stubGlobal('CSS', { supports: (_: string, value: string) => /^#[\da-f]{6}$/.test(value) });
  expect(drawn('var(--site-accent)', names)).toEqual(['Accent', 'rgb(170, 85, 34)']);
  expect(drawn('#ffffff')).toEqual(['#ffffff', 'rgb(255, 255, 255)']);
  expect(drawn('2px solid var(--site-accent)', names)).toEqual(['2px solid Accent', undefined]);
  expect(drawn('')).toEqual(['As in the design', undefined]);
});
