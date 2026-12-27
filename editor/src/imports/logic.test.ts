import { describe, expect, it } from 'vitest';
import type { Choices, Job, Outcome, Plan, Progress, Step } from './api';
import {
  fieldTargetOf, found, goesOnline, linkTo, listOf, listPages, nameOf, oldAddress, overall, results, stateOf, staysBehind, targetOf, toggled, withCollection,
  withField, withKind,
} from './logic';

const step = (name: Step, part: Partial<Record<Outcome, number>>, live: { to_publish?: number; published?: number } = {}): Progress => {
  const counts = { pending: 0, done: 0, reused: 0, skipped: 0, failed: 0, undone: 0, ...part };
  return { step: name, total: Object.values(counts).reduce((a, b) => a + b), to_publish: 0, published: 0, ...live, ...counts };
};
const job = (state: Job['state'], progress: Progress[]) => ({ state, progress });
const choices: Choices = {
  collections: {}, fields: { posts: { body: 'skip' } }, on_conflict: 'rename', pages: true, redirects: true, layouts: true,
  start_page: false, known: 'skip', menu: true, schedule: true, publish: 'as_before', skip_hosts: [], people: {},
  kinds: {}, names: {}, public: [], look: false, forms: true, decisions: {},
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
    expect(now).toEqual({ part: 5 / 8, step: 'Items' });
  });

  it('is at the start when nothing is known yet', () => {
    expect(overall(job('running', []))).toEqual({ part: 0, step: 'Finishing' });
  });
});

it('tells an import that stopped from an undo that stopped', () => {
  expect(stateOf({ state: 'failed', is_undo: false })).toBe('Stopped');
  expect(stateOf({ state: 'failed', is_undo: true })).toBe('Taken back in part');
});

it('counts everything that goes online, as the report does', () => {
  const list = (kind: string, n: number) => ({ kind, counts: { public: n } });
  const plan = { collections: [list('posts', 3), list('terms', 2), list('authors', 1)], pages: { counts: { public: 1 } } } as unknown as Plan;
  expect(goesOnline(plan)).toEqual({ all: 7, groups: 3 });
});

it('says of old feed addresses that they wait for the address of the site', () => {
  const progress = [step('redirect', { done: 9 })];
  expect(results({ progress, next: { feeds_wait: 4 } as Job['next'] })).toEqual(['9 old addresses lead to their new pages (4 for feeds, once the site has its web address)']);
  expect(results({ progress, next: { feeds_wait: 0 } as Job['next'] })).toEqual(['9 old addresses lead to their new pages']);
});

it('says what an import came to', () => {
  const lines = results({ progress: [
    step('collection', { done: 1, reused: 1 }), step('item', { done: 1200, failed: 2 }, { published: 1000 }), step('page', { done: 1 }), step('file', {}),
  ] });
  expect(lines).toEqual([
    '1 new content type (1 here already)', `${(1200).toLocaleString()} items (${(1000).toLocaleString()} online, 2 failed)`, '1 page',
  ]);
  expect(results({ progress: [step('collection', { reused: 6 }), step('file', { reused: 1 })] }))
    .toEqual(['6 content types, here already', '1 file, here already']);
  // One step sets up the menu and the colors: the report says which it was.
  const looks = { progress: [step('look', { done: 1 }), step('form', { done: 2 })] };
  expect(results(looks, { menu: null, look: true })).toEqual(['2 forms', 'The colors and fonts of the old site']);
});

describe('what a plan says in words', () => {
  const plan = {
    comments: { total: 0, approved: 0 }, notes: [], forms: { total: 0, list: [], reason: null }, collections: [], files: { total: 0, download: 0, unused: 0, hosts: [] }, lists: [],
  } as unknown as Plan;
  const note = (kind: string, name: string, detail = '') => ({ kind, name, detail, count: 1, items: [] });

  it('names what stays at the old site', () => {
    expect(staysBehind(plan, 'CSV')).toEqual([]);
    const all = {
      ...plan,
      comments: { total: 12, approved: 10 },
      notes: [
        note('shortcode', 'contact-form-7'), note('content_type', 'wpcf7_contact_form'), note('shortcode', 'rev_slider'),
        note('content_type', 'shop_order'), note('field', 'mood', 'Pages have no custom fields. The value stays in the export file.'),
        note('visibility', 'private'), note('block', 'Elementor'),
      ],
      collections: [{ source: 'posts', name: 'Posts', target: { existing: 'posts' }, fields: [
        { name: 'Price', target: 'skip', filled: 3 }, { name: 'Empty', target: 'skip', filled: 0 },
      ] }],
    } as unknown as Plan;
    expect(staysBehind(all, 'WordPress')).toEqual([
      '12 comments by visitors. This site has no comments.',
      'Forms, and what people sent with them. Build them again under Forms.',
      'Orders, coupons and other data of the shop.',
      'What plugins showed inside the text: rev_slider.',
      'Custom fields of pages: mood. Those of items come along.',
      'Fields of Posts that go nowhere here: Price.',
      'The theme, plugins and their settings, and the accounts of writers and readers.',
    ]);
  });

  it('counts what is in a file', () => {
    const of = (name: string, kind: string, total: number) => ({ name, kind, counts: { total } });
    const collections = [of('Posts', 'posts', 7), of('Simple', 'other', 3), of('Tags', 'terms', 1)];
    expect(found({ ...plan, collections, pages: { counts: { total: 1 } } } as unknown as Plan)).toBe('7 posts, 3 items in Simple, 1 item in tags and 1 page');
  });

  it('names only the lists that are made', () => {
    const collections = [{ source: 'posts', name: 'Posts' }, { source: 'events', name: 'Events' }, { source: 'tags', name: 'Tags' }];
    const lists = [
      { collection: 'posts', path: 'posts', place: 'new' }, { collection: 'events', path: 'dates', place: { page: 'dates' } },
      { collection: 'tags', path: 'tags', place: 'taken' },
    ];
    expect(listPages({ ...plan, collections, lists } as unknown as Plan)).toBe('Posts at /posts/ and Events on your page /dates/');
    expect(listPages(plan)).toBe('');
  });
});

it('suggests the address of the old site when visitors could open it', () => {
  expect(oldAddress('http://www.marsh.example/blog/')).toBe('https://www.marsh.example');
  for (const raw of [null, '', 'marsh.example', 'http://localhost:8080', 'http://127.0.0.1:4963', 'ftp://marsh.example']) {
    expect(oldAddress(raw)).toBe('');
  }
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

  it('gives an entry one day of publication', () => {
    const once = withField(choices, 'posts', 'day', 'published');
    expect(withField(once, 'posts', 'made', 'published').fields).toEqual({ posts: { body: 'skip', made: 'published' } });
    expect(fieldTargetOf({ target: 'published' } as Parameters<typeof fieldTargetOf>[0])).toBe('published');
    expect(withKind(withKind(choices, 'posts', 'price', 'number'), 'posts', 'on', 'bool').kinds).toEqual({ posts: { price: 'number', on: 'bool' } });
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
