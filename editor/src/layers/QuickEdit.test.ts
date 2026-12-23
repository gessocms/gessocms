// @vitest-environment jsdom
import { expect, it } from 'vitest';
import type { Node } from '../state';
import { entries, told } from './QuickEdit';

const block = (id: string, kind: string, children: Node[] = [], binding?: object) =>
  ({ id, kind, props: {}, style: {}, children, ...(binding && { binding }) }) as unknown as Node;

it('keeps what the items of a list show with the list', () => {
  const date = block('date', 'text', [], { collection: 'posts', props: { label: '$published_at' } });
  const list = block('list', 'collection-list', [block('card', 'container', [block('photo', 'image'), date])], { collection: 'posts' });
  const page = block('page', 'page', [block('title', 'heading'), block('part', 'section', [list, block('end', 'text')])]);
  const ids = (all: ReturnType<typeof entries>): unknown[] => all.map(({ node, inside }) => (inside.length ? [node.id, ids(inside)] : node.id));
  expect(ids(entries(page))).toEqual(['title', ['list', ['photo', 'date']], 'end']);
  expect(told(date, 'Paragraph')).toBe('Date published');
  expect(told(block('empty', 'text'), 'Paragraph')).toBe('Paragraph');
});
