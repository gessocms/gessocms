import { expect, it } from 'vitest';
import cases from '../../../crates/gesso-core/src/mirror.cases.json';
import type { Node } from '../state/types';
import { cssOk } from './css';
import { mirror, mirrored } from './mirror';

// gesso-core checks the same file, so the canvas shows the page that visitors get.
it('turns styles around as published pages do', () => {
  expect(cases.length).toBeGreaterThan(15);
  for (const [prop, value, to, said] of cases) expect(mirror(prop!, value!), `${prop}: ${value}`).toEqual([to, said]);
});

it('says what differs, and nothing about blocks that look the same', () => {
  const block = (id: string, style: Record<string, string>, ...children: Node[]) => ({ id, kind: 'container', props: {}, style, children }) as unknown as Node;
  const root = block('p', {}, block('a', { 'margin-left': '4px', 'mobile:margin-right': '2px', color: 'red' }), block('b', { padding: '4px' }), block('c', { 'margin-left': '1px', 'margin-right': '2px' }));
  expect(mirrored(root, { b: { 'dark:color': '#fff' } })).toEqual({
    a: { 'margin-left': '', 'margin-right': '4px', 'mobile:margin-right': '', 'mobile:margin-left': '2px' },
    b: { 'dark:color': '#fff' },
    c: { 'margin-left': '2px', 'margin-right': '1px' },
  });
  // The canvas leaves out what is empty.
  expect(cssOk('margin-left', '')).toBe(false);
});
