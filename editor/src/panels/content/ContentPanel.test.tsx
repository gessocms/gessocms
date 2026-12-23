import { expect, it } from 'vitest';
import type { Node } from '../../state/types';
import { shownOn } from './ContentPanel';

it('names the collections that a page shows something of', () => {
  const node = (id: string, children: Node[] = [], collection?: string): Node => ({
    id, kind: 'section', props: {}, style: {}, children, ...(collection && { binding: { collection, field: 'title' } }),
  } as Node);
  const root = node('root', [node('a', [node('b', [], 'posts')], 'posts'), node('c', [node('d', [], 'team')])]);
  expect([...shownOn(root)]).toEqual(['posts', 'team']);
  expect(shownOn(undefined).size).toBe(0);
});
