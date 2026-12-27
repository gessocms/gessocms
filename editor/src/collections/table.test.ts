import { expect, it } from 'vitest';
import { NEW } from '../state/standing';
import { countOf, statusOf, stateOf, TABS } from './table';

it('says what visitors see, and the review beside it', () => {
  expect(statusOf({ state: 'draft', standing: NEW })).toEqual(['Draft']);
  expect(statusOf({ state: 'changed', standing: { ...NEW, public: true, pending: 'changes', review: 'in_review' } })).toEqual([
    'Live. Changes not published', 'Waiting for review',
  ]);
  expect(statusOf({ state: 'draft', standing: { ...NEW, unreadBy: 'Claude' } })).toEqual(['Draft', 'Made by Claude, not read yet']);
  expect(statusOf({ state: 'trashed', standing: NEW })).toEqual(['In the trash']);
});

it('has a list of everything visitors see, and counts an item wherever it belongs', () => {
  const counts = { total: 10, live: 6, draft: 3, published: 4, changed: 2, approved: 1, scheduled: 2, trashed: 5 };
  expect(TABS.map((tab) => [tab.name, countOf(counts, tab.state)])).toEqual([
    ['All', 10], ['Live', 6], ['Changes not published', 2], ['Approved', 1], ['Scheduled', 2], ['Drafts', 3], ['Trash', 5],
  ]);
  // Links and saved views from before.
  expect(stateOf('published')).toBe('live');
});
