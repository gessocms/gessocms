import { expect, it } from 'vitest';
import type { Node } from '../../state';
import { colorAround } from './around';

const node = (id: string, kind: string, style: object, ...children: Node[]) => ({ id, kind, props: id === 'band' ? { classes: 'dark' } : {}, style, children }) as unknown as Node;
const names = { text: [], buttons: [], classes: [{ id: 'dark', name: 'Dark', style: { color: 'var(--site-paper)' } }] } as unknown as Parameters<typeof colorAround>[3];
const page = node('page', 'page', {},
  node('plain', 'text', {}),
  node('band', 'section', {}, node('box', 'container', { 'mobile:color': '#111111', 'dark:color': '#eeeeee' }, node('in', 'text', {}), node('go', 'link', {}))));

it('finds the color that a text without one of its own has', () => {
  expect(colorAround(page, 'plain', '', names)).toBe('var(--site-ink)');
  expect(colorAround(page, 'in', '', names)).toBe('var(--site-paper)');
  expect(colorAround(page, 'in', 'mobile:', names)).toBe('#111111');
  expect(colorAround(page, 'in', '', names, 'dark:')).toBe('#eeeeee');
  expect(colorAround(page, 'go', '', names)).toBe('var(--site-link)');
  expect(colorAround(page, 'gone', '', names)).toBeUndefined();
});
