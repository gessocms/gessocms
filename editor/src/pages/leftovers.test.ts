import { expect, it } from 'vitest';
import type { Node } from '../state/types';
import { leftovers, openFirst } from './leftovers';

const page = (...children: Node[]): Node => ({ id: 'p', kind: 'page', props: {}, children });
const list = (collection: string): Node => ({ id: collection, kind: 'collection-list', props: {}, binding: { collection }, children: [] });
const link = (text: string, href: string): Node => ({ id: href, kind: 'link', props: { text, href }, children: [] });

it('says when a list on the page has nothing to show', () => {
  const root = page(list('posts'), list('team'), list('old'));
  const lists = { posts: { name: 'Posts', items: [] }, team: { name: 'Team', items: [{}] } };
  const [[label, message]] = leftovers(root, lists);
  expect(label).toBe('Collection lists');
  expect(message).toBe(
    'Posts has no published items, so its list shows nothing. The collection “old” no longer exists, so its list shows nothing.',
  );
  expect(leftovers(page(list('team')), lists)).toEqual([['Collection lists', '']]);
  expect(leftovers(page(list('team')), null)[0][1]).toContain('Could not check');
  expect(leftovers(page(), {})).toEqual([]);
});

it('says when a list has no collection, since it is not published', () => {
  const unset: Node = { id: 'unset', kind: 'collection-list', props: {}, children: [] };
  const message = (root: Node, lists?: Parameters<typeof leftovers>[1]) => leftovers(root, lists)[0]?.[1];
  // Known without asking the server.
  expect(message(page(unset))).toBe(
    'Choose a collection for the list that has none, or it and the blocks in it will not be published.',
  );
  expect(message(page({ id: 'box', kind: 'section', props: {}, children: [unset, unset] }), {})).toMatch(/^Choose a collection for 2 lists/);
  expect(message(page(unset, list('team')), { team: { name: 'Team', items: [] } })).toMatch(/not be published\. Team has no/);
});

it('finds addresses a starter came with, and no real ones', () => {
  const root = page(
    link('hello@example.com', 'mailto:hello@example.com'),
    { id: 'e', kind: 'embed', props: { href: 'https://calendly.com/studio-maya/intro' }, children: [] },
    link('Shop', 'https://shop.acme.example/'),
  );
  const [[label, message]] = leftovers(root, {});
  expect(label).toBe('Sample addresses');
  expect(message).toBe('Replace hello@example.com, https://calendly.com/studio-maya, https://shop.acme.example with your own.');
  const real = page(link('ana@examplebakery.com', 'https://example.community/'), link('Book', 'https://calendly.com/ana'));
  expect(leftovers(real, {})).toEqual([]);
});

it('puts what needs attention on top', () => {
  expect(openFirst([['Title', ''], ['Images', 'Add alt text.'], ['Links', ''], ['Lists', 'Empty.']]).map(([label]) => label)).toEqual([
    'Images',
    'Lists',
    'Title',
    'Links',
  ]);
});
