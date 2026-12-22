import { describe, expect, it } from 'vitest';
import type { Node } from '../state/types';
import { compareTrees } from './compareTrees';

const page = (children: Node[]): Node => ({ id: 'root', kind: 'page', props: {}, children });
const text = (id: string, value = id): Node => ({ id, kind: 'text', props: { text: value }, children: [] });

describe('version comparison', () => {
  it('counts edits and ignores position shifts caused by insertions or removals', () => {
    const before = page([text('one'), text('two'), text('three')]);
    const after = page([text('new'), text('two', 'Edited'), text('three')]);
    expect(compareTrees(before, after)).toEqual({ added: 1, removed: 1, edited: 1, moved: 0 });
  });

  it('counts a changed collection field or limit as an edit', () => {
    const list = (limit: number): Node => ({ id: 'list', kind: 'collection-list', props: {}, binding: { collection: 'posts', list: { limit } }, children: [] });
    const before = page([list(3), { ...text('a'), binding: { collection: 'posts', field: 'title' } }]);
    const after = page([list(5), { ...text('a'), binding: { collection: 'posts', field: 'body' } }]);
    expect(compareTrees(before, after)).toMatchObject({ edited: 2 });
    expect(compareTrees(before, structuredClone(before))).toMatchObject({ edited: 0 });
  });

  it('counts reordered and reparented elements', () => {
    const section = (children: Node[]): Node => ({ id: 'section', kind: 'section', props: {}, children });
    const before = page([text('one'), text('two'), text('three'), section([])]);
    const after = page([text('two'), text('one'), section([text('three')])]);
    expect(compareTrees(before, after)).toEqual({ added: 0, removed: 0, edited: 0, moved: 3 });
    expect(compareTrees(after, after)).toEqual({ added: 0, removed: 0, edited: 0, moved: 0 });
  });
});
