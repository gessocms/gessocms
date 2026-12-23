import { describe, expect, it } from 'vitest';
import type { Choices, Job, Outcome, Progress, Step } from './api';
import { fieldTargetOf, linkTo, listOf, nameOf, overall, results, stateOf, targetOf, toggled, withCollection, withField } from './logic';

const step = (name: Step, part: Partial<Record<Outcome, number>>, live: { to_publish?: number; published?: number } = {}): Progress => {
  const counts = { pending: 0, done: 0, reused: 0, skipped: 0, failed: 0, undone: 0, ...part };
  return { step: name, total: Object.values(counts).reduce((a, b) => a + b), to_publish: 0, published: 0, ...live, ...counts };
};
const job = (state: Job['state'], progress: Progress[]) => ({ state, progress });
const choices: Choices = {
  collections: {}, fields: { posts: { body: 'skip' } }, on_conflict: 'rename', pages: true, redirects: true, layouts: true,
  start_page: false, publish: 'as_before', skip_hosts: [], people: {},
};

describe('how far an import is', () => {
  it('counts a file for more than an entry, and names what is worked on', () => {
    const now = overall(job('running', [step('file', { done: 1, pending: 1 }), step('item', { pending: 20 })]));
    expect(now).toEqual({ part: 10 / 40, step: 'Pictures and files' });
  });

  it('is not finished before everything is online', () => {
    const now = overall(job('running', [step('item', { done: 10 }, { to_publish: 5, published: 5 })]));
    expect(now).toEqual({ part: 15 / 20, step: 'Putting it online' });
    expect(overall(job('running', [step('item', { done: 10 }, { published: 10 })])).part).toBe(1);
  });

  it('goes backwards from the last step when it is taken back', () => {
    const now = overall(job('undoing', [step('collection', { done: 1 }), step('item', { done: 2, undone: 1 }), step('page', { undone: 4 })]));
    expect(now).toEqual({ part: 5 / 8, step: 'Entries' });
  });

  it('is at the start when nothing is known yet', () => {
    expect(overall(job('running', []))).toEqual({ part: 0, step: 'Finishing' });
  });
});

it('tells an import that stopped from an undo that stopped', () => {
  expect(stateOf({ state: 'failed', is_undo: false })).toBe('Stopped');
  expect(stateOf({ state: 'failed', is_undo: true })).toBe('Taken back in part');
});

it('says what an import came to', () => {
  const lines = results({ progress: [
    step('collection', { done: 1, reused: 1 }), step('item', { done: 1200, failed: 2 }, { published: 1000 }), step('page', { done: 1 }), step('file', {}),
  ] });
  expect(lines).toEqual([
    '1 new collection (1 here already)', `${(1200).toLocaleString()} entries (${(1000).toLocaleString()} online, 2 failed)`, '1 page',
  ]);
  expect(results({ progress: [step('collection', { reused: 6 }), step('file', { reused: 1 })] }))
    .toEqual(['6 collections, here already', '1 file, here already']);
});

it('names remarks in words', () => {
  expect(nameOf({ kind: 'shortcode', name: 'gallery-pro' })).toBe('Shortcode: gallery-pro');
  expect(nameOf({ kind: 'visibility', name: 'password' })).toBe('Behind a password');
  expect(nameOf({ kind: 'media', name: '' })).toBe('File');
  expect(nameOf({ kind: 'file', name: 'encoding' })).toBe('Encoding');
  expect(nameOf({ kind: 'file', name: 'posts/a.md' })).toBe('posts/a.md');
});

describe('choices', () => {
  it('forgets the fields of a collection that goes somewhere else', () => {
    const next = withCollection(choices, 'posts', 'to:articles');
    expect(next.collections).toEqual({ posts: { existing: 'articles' } });
    expect(next.fields).toEqual({});
    expect(choices.fields).toEqual({ posts: { body: 'skip' } });
    expect(withCollection(choices, 'tags', 'new', 'tags').collections).toEqual({ tags: { new: { route: 'tags' } } });
    expect(withCollection(choices, 'tags', 'skip').collections).toEqual({ tags: 'skip' });
  });

  it('keeps the other fields when one changes', () => {
    expect(withField(choices, 'posts', 'title', 'to:name').fields).toEqual({ posts: { body: 'skip', title: { existing: 'name' } } });
    expect(withField(choices, 'tags', 'title', 'new').fields).toEqual({ posts: { body: 'skip' }, tags: { title: 'new' } });
  });

  it('shows in the menus what the server planned', () => {
    const c = { target: { existing: 'articles' } } as Parameters<typeof targetOf>[0];
    expect(targetOf(c)).toBe('to:articles');
    expect(targetOf({ ...c, target: { new: 'posts' } })).toBe('new');
    expect(fieldTargetOf({ target: { existing: { key: 'name' } } } as Parameters<typeof fieldTargetOf>[0])).toBe('to:name');
  });

  it('turns one of a list on and off', () => {
    expect(toggled(['a'], 'b', true)).toEqual(['a', 'b']);
    expect(toggled(['a', 'b'], 'b', true)).toEqual(['a', 'b']);
    expect(toggled(['a', 'b'], 'a', false)).toEqual(['b']);
  });
});

it('links to what can be opened, and to nothing else', () => {
  expect(linkTo('item', 'a&b')).toBe('?item=a%26b');
  expect(linkTo('list', 'x')).toBe('?page=x');
  expect(linkTo('redirect', 'x')).toBe('');
  expect(linkTo('item', null)).toBe('');
});

it('joins words the way people do', () => {
  expect([listOf([]), listOf(['a']), listOf(['a', 'b', 'c'])]).toEqual(['', 'a', 'a, b and c']);
});
