import { expect, it } from 'vitest';
import type { Node } from './types';
import { findLinking } from './find';

const node = (id: string, kind: string, props: object, children: Node[] = []) => ({ id, kind, props, children }) as unknown as Node;

it('finds the block with a link to an address, in its words or as where it leads', () => {
  const root = node('page', 'page', {}, [
    node('words', 'text', { text: 'See <a href="/about/#team">us</a> and <a href="/blog/long">this</a>.' }),
    node('button', 'button', { label: '/prices', href: '/prices?from=home' }),
    node('list', 'collection-list', { collection: 'posts' }),
  ]);
  expect(findLinking(root, ['/about/'])?.id).toBe('words');
  expect(findLinking(root, ['/blog/long/'])?.id).toBe('words');
  expect(findLinking(root, ['/gone/', '/prices/'])?.id).toBe('button');
  expect(findLinking(root, ['/blog/'])).toBeUndefined();
});
