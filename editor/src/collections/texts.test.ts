import { expect, it } from 'vitest';
import { hitCommand, type Hit } from './texts';

const hit = (more: Partial<Hit>): Hit => ({ kind: 'page', id: 'p1', title: 'Contact', before: 'Call ', found: '555-0100', after: ' now', inTitle: false, ...more });

it('leads to the block, the field or the file that has it', () => {
  expect(hitCommand(hit({ at: 'b1' }))).toMatchObject({ page: 'p1', url: '?page=p1&block=b1', around: ['Call ', '555-0100', ' now'] });
  expect(hitCommand(hit({ kind: 'item', id: 'i1', at: 'body', collectionId: 'c1' })).url).toBe('?item=i1&field=body');
  expect(hitCommand(hit({ kind: 'item', id: 'i1' })).url).toBe('?item=i1');
  expect(hitCommand(hit({ kind: 'menu', id: 'link-0' })).url).toBe('?tab=Navigation');
  expect(hitCommand(hit({ kind: 'menu', id: 'footer' })).url).toBe('?tab=Navigation&at=footer');
  expect(hitCommand(hit({ kind: 'media', id: 'f1', path: '/media/a.png' })).url).toBe('?tab=Media&file=f1');
  expect(hitCommand(hit({ kind: 'media', id: 'f1' })).page).toBeUndefined();
});

it('says what it is and where it stands, and does not repeat a title', () => {
  const standing = { public: true, pending: 'none' as const, goesLiveAt: null, review: null, unreadBy: null };
  expect(hitCommand(hit({ kind: 'item', collectionId: 'c1', standing, inTitle: true }))).toMatchObject({ collection: 'c1', note: 'Live', around: undefined });
  expect(hitCommand(hit({ kind: 'section' })).note).toBe('Shared part');
  expect(hitCommand(hit({ language: 'Deutsch', standing })).note).toBe('Page · Deutsch · Live');
});
