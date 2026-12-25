import { expect, it } from 'vitest';
import cases from '../../../crates/gesso-render/tests/canvas_cases.json';
import type { Node } from '../state/types';
import { hardInTheDark } from '../pages/readable';
import { night, type NightNames } from './night';

const { names, tree, needs } = cases.dark as unknown as { names: NightNames; tree: Node; needs: Record<string, Record<string, string>> };

// gesso-render checks the same file, so the canvas shows the dark page that visitors get.
it('gives blocks what they need in dark mode, as published pages do', () => {
  expect(night(tree, names)).toEqual(needs);
});

it('finds words that are hard to read in dark mode only', () => {
  const text = (id: string, style: Record<string, string>) => ({ id, kind: 'text', props: { text: id }, style, children: [] }) as unknown as Node;
  const root = { id: 'p', kind: 'page', props: {}, children: [text('fixed', { color: '#333333' }), text('chosen', { 'dark:color': '#222222' }), text('fine', {})] } as Node;
  expect(hardInTheDark(root, { type: [], ...names } as never).map(({ id }) => id)).toEqual(['chosen']);
});
