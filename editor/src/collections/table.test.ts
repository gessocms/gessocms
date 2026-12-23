import { expect, it } from 'vitest';
import { countOf, statusOf, TABS } from './table';

it('calls what waits for its moment scheduled, whatever its draft is', () => {
  const at = '2099-03-20T12:00:00.000Z';
  for (const state of ['draft', 'changed'] as const) {
    const [name, more] = statusOf({ state, review: 'approved', scheduled_for: at });
    expect(name).toBe('Scheduled');
    expect(more).toMatch(/^goes live .*2099/);
  }
  expect(statusOf({ state: 'draft', review: null, scheduled_for: null })).toEqual(['Draft']);
});

it('has a list of what is scheduled, and counts it once', () => {
  const counts = { draft: 3, published: 4, changed: 1, scheduled: 2, trashed: 5 };
  expect(TABS.map((tab) => [tab.name, countOf(counts, tab.state)])).toEqual([
    ['All', 10], ['Drafts', 3], ['Scheduled', 2], ['Changed', 1], ['Published', 4], ['Trash', 5],
  ]);
});
