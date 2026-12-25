import { NEW } from './standing';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { fixturePage } from '../api/fixtures';
import { applyPatch, findNode, subtreeIds } from './patch';
import { createStore, enableEditing } from './edits';
import { patchTo } from './history';
import { createDoc, fitDevice, store, type DocStore } from './store';
import { canEdit } from './role';
import './index';
import type { Node, Patch } from './types';

beforeEach(() => {
  try {
    sessionStorage.clear();
  } catch {
    /* node */
  }
});

it('follows the window with the width of the page until somebody chooses one', () => {
  const doc = createDoc();
  const at = (width: number) => (fitDevice(doc, width), doc.getState().device);
  expect([1200, 500, 600, 1200, 500].map(at)).toEqual(['desktop', 'mobile', 'mobile', 'desktop', 'mobile']);
  doc.setDevice('mobile');
  expect(at(1200)).toBe('mobile');
  doc.setDevice('desktop');
  expect(at(500)).toBe('desktop');
});

const fresh = () => structuredClone(fixturePage);
const ids = (n: { children: { id: string }[] }) => n.children.map((c) => c.id);
const title = (s: DocStore) => (findNode(s.getState().page!.root, 'hero-title')?.props as { text: string }).text;

describe('store', () => {
  it('records what visitors see without clearing undo', () => {
    const s = createStore();
    const live = { ...NEW, public: true };
    const id = 'page_home';
    s.load({ ...fresh(), standing: live });
    s.apply([{ op: 'set', id: 'hero-title', prop: 'text', value: 'Hi' }]);
    expect(s.getState().page?.standing).toEqual({ ...live, pending: 'changes' });
    s.setStanding(id, live);
    expect(s.getState().page?.standing).toEqual(live);
    expect(s.canUndo()).toBe(true);
    // A day that is planned stays planned, whatever is typed until then.
    const planned = { ...live, pending: 'planned' as const, goesLiveAt: '2099-01-01T00:00:00Z' };
    s.setStanding(id, planned);
    s.apply([{ op: 'set', id: 'hero-title', prop: 'text', value: 'Again' }]);
    expect(s.getState().page?.standing).toEqual({ ...planned, olderPlan: true });
    s.setStanding('other', NEW);
    s.undo();
    expect(s.getState().page?.standing).toEqual({ ...planned, olderPlan: true });
    // Typing does not put a draft online.
    s.setStanding(id, NEW);
    s.apply([{ op: 'set', id: 'hero-title', prop: 'text', value: 'Draft' }]);
    expect(s.getState().page?.standing).toEqual(NEW);
  });

  it('loads a fixture page', () => {
    const s = createStore();
    s.load(fresh());
    expect(s.getState().page?.name).toBe('Home');
    expect(s.getState().selection).toBeNull();
  });

  it('applies set and notifies subscribers', () => {
    const s = createStore();
    s.load(fresh());
    const fn = vi.fn();
    s.subscribe(fn);
    s.apply([{ op: 'set', id: 'hero-title', prop: 'text', value: 'Hi' }]);
    expect(findNode(s.getState().page!.root, 'hero-title')?.props).toMatchObject({ text: 'Hi' });
    expect(fn).toHaveBeenCalledTimes(1);
  });

  it('selects only existing nodes and clears selection on removal', () => {
    const s = createStore();
    s.load(fresh());
    s.select('nope');
    expect(s.getState().selection).toBeNull();
    s.select('hero-sub');
    expect(s.getState().selection).toBe('hero-sub');
    s.apply([{ op: 'remove', id: 'hero' }]);
    expect(s.getState().selection).toBeNull();
  });

  it('does not fold a later edit into a kept step', () => {
    const s = createStore();
    s.load(fresh());
    s.applyKept([{ op: 'set', id: 'hero-title', prop: 'text', value: 'Kept heading' }]);
    s.apply([{ op: 'set', id: 'hero-title', prop: 'text', value: 'Manual' }]);
    s.undo();
    expect(findNode(s.getState().page!.root, 'hero-title')?.props).toMatchObject({ text: 'Kept heading' });
    expect(s.canUndo()).toBe(true);
    s.undo();
    expect(findNode(s.getState().page!.root, 'hero-title')?.props).toMatchObject({
      text: 'Make something quiet.',
    });
    expect(s.canUndo()).toBe(false);
  });

  it('throws when applying without a page', () => {
    expect(() => createStore().apply([])).toThrow();
  });

  it('keeps a patch as one undo step without saving it again or clearing earlier edits', () => {
    const save = vi.fn();
    const s = enableEditing(createDoc(), { save });
    s.load({ ...fresh(), siteId: 'site_1' });
    s.apply([{ op: 'set', id: 'hero-title', prop: 'text', value: 'User edit' }]);
    expect(save).toHaveBeenCalledTimes(1);
    s.applyKept([{ op: 'set', id: 'hero-title', prop: 'text', value: 'Kept heading' }]);
    expect(save).toHaveBeenCalledTimes(1);
    expect(title(s)).toBe('Kept heading');
    s.undo();
    expect(title(s)).toBe('User edit');
    expect(save).toHaveBeenLastCalledWith([{ op: 'set', id: 'hero-title', prop: 'text', value: 'User edit' }]);
    s.undo();
    expect(title(s)).toBe('Make something quiet.');
    expect(s.canUndo()).toBe(false);
  });

  it('cannot be edited before saving is ready', () => {
    const s = createDoc();
    s.load(fresh());
    s.apply([{ op: 'set', id: 'hero-title', prop: 'text', value: 'Lost?' }]);
    expect(title(s)).toBe('Make something quiet.');
    expect(s.canUndo()).toBe(false);
  });
});

describe('gestures', () => {
  let gesture: string | undefined;
  const start = () => {
    gesture = undefined;
    const s = enableEditing(createDoc(), { gesture: () => gesture });
    s.load(fresh());
    return s;
  };
  const size = (value: string): Patch => [{ op: 'set_style', id: 'hero-title', prop: 'font-size', value }];
  const read = (s: DocStore) => findNode(s.getState().page!.root, 'hero-title')?.style?.['font-size'];

  it('makes a long drag one undo step and leaves earlier steps alone', () => {
    const s = start();
    s.apply([{ op: 'set', id: 'hero-title', prop: 'text', value: 'Before' }]);
    vi.useFakeTimers();
    try {
      gesture = 'drag1';
      for (let i = 0; i < 400; i++) {
        s.apply(size(`${i}px`));
        vi.advanceTimersByTime(100);
      }
      gesture = 'drag2';
      s.apply(size('5px'));
    } finally {
      vi.useRealTimers();
    }
    s.undo();
    expect(read(s)).toBe('399px');
    s.undo();
    expect(read(s)).toBeUndefined();
    s.undo();
    expect(title(s)).toBe('Make something quiet.');
    s.redo();
    s.redo();
    expect(read(s)).toBe('399px');
  });

  it('restores every field a gesture touched', () => {
    const s = start();
    s.apply(size('20px'));
    gesture = 'drag1';
    s.apply([...size('30px'), { op: 'set_style', id: 'hero-title', prop: 'color', value: '#111111' }]);
    s.apply(size('40px'));
    s.undo();
    expect(findNode(s.getState().page!.root, 'hero-title')?.style).toEqual({ 'font-size': '20px' });
  });

  it('leaves no step when a drag ends where it began', () => {
    const s = start();
    gesture = 'drag1';
    s.apply(size('30px'));
    s.apply([{ op: 'unset_style', id: 'hero-title', prop: 'font-size' }]);
    expect(s.canUndo()).toBe(false);
  });

  it('never folds adding or moving a block into another step', () => {
    const s = start();
    gesture = 'drag1';
    s.apply(size('30px'));
    s.apply([{ op: 'move', id: 'hero-cta', parent: 'hero', index: 0 }]);
    s.apply(size('31px'));
    s.undo();
    expect(read(s)).toBe('30px');
    s.undo();
    expect(ids(findNode(s.getState().page!.root, 'hero')!)[0]).toBe('hero-title');
  });
});

describe('refresh', () => {
  it('keeps the selection and the undo steps that others did not write over', () => {
    const s = createStore(false, null);
    s.load(fresh());
    s.apply([{ op: 'set', id: 'hero-title', prop: 'text', value: 'Mine' }]);
    s.select('hero-sub');
    s.apply([{ op: 'set', id: 'hero-sub', prop: 'text', value: 'Mine too' }]);
    const theirs = applyPatch(s.getState().page!.root, [
      { op: 'set', id: 'hero-sub', prop: 'text', value: 'Theirs' },
      { op: 'insert', parent: 'root', index: 0, node: { id: 'n1', kind: 'text', props: { text: 'New' }, children: [] } },
    ]);
    s.refresh({ ...s.getState().page!, root: theirs, revision: 9 });
    expect(s.getState()).toMatchObject({ selection: 'hero-sub', page: { revision: 9 } });
    s.undo();
    expect(title(s)).toBe('Make something quiet.');
    expect(findNode(s.getState().page!.root, 'hero-sub')?.props).toEqual({ text: 'Theirs' });
    expect(s.canUndo()).toBe(false);
    s.redo();
    expect(title(s)).toBe('Mine');
  });

  it('does not jump to an older state of a text that others wrote over', () => {
    const s = createStore(false, null);
    s.load(fresh());
    s.apply([{ op: 'set', id: 'hero-title', prop: 'text', value: 'First' }]);
    s.select('hero-sub');
    s.apply([{ op: 'set', id: 'hero-title', prop: 'text', value: 'Second' }]);
    s.refresh({ ...s.getState().page!, root: applyPatch(s.getState().page!.root, [{ op: 'set', id: 'hero-title', prop: 'text', value: 'First' }]) });
    s.undo();
    expect(title(s)).toBe('First');
  });

  it('can still undo adding and removing blocks', () => {
    const s = createStore(false, null);
    s.load(fresh());
    s.apply([{ op: 'insert', parent: 'hero', index: 0, node: { id: 'n1', kind: 'text', props: { text: 'x' }, children: [] } }]);
    s.apply([{ op: 'remove', id: 'footer' }]);
    // The server sends keys in another order and always has a style.
    const root = JSON.parse(
      JSON.stringify(s.getState().page!.root).replace('{"id":"n1","kind":"text"', '{"style":{},"kind":"text","id":"n1"'),
    ) as Node;
    s.refresh({ ...s.getState().page!, root: applyPatch(root, [{ op: 'move', id: 'n1', parent: 'hero', index: 2 }]) });
    s.undo();
    s.undo();
    expect(subtreeIds(s.getState().page!.root)).toEqual(subtreeIds(fresh().root));
  });

  it('drops the selection with its block', () => {
    const s = createStore(false, null);
    s.load(fresh());
    s.select('hero-cta');
    const root = applyPatch(fresh().root, [{ op: 'remove', id: 'hero' }]);
    s.refresh({ ...fresh(), root });
    expect(s.getState().selection).toBeNull();
  });
});

describe('replace', () => {
  const type = (s: DocStore, value: string) => s.apply([{ op: 'set', id: 'hero-title', prop: 'text', value }]);

  it('is one step above the older ones, so undo brings the draft back', () => {
    const s = createStore(false, null);
    s.load(fresh());
    type(s, '');
    s.select('hero-sub');
    type(s, 'Live');
    const live = structuredClone(s.getState().page!);
    s.select('hero');
    type(s, 'Live, and one more sentence');
    s.apply([{ op: 'remove', id: 'footer' }]);
    s.apply([{ op: 'insert', parent: 'root', index: 0, node: { id: 'n1', kind: 'text', props: { text: 'x' }, children: [] } }]);
    const draft = structuredClone(s.getState().page!.root);
    expect(s.replace({ ...live, revision: 9 })).toBe(true);
    expect(s.getState().page).toEqual({ ...live, revision: 9 });
    s.undo();
    expect(s.getState().page!.root).toEqual(draft);
    s.redo();
    expect(s.getState().page!.root).toEqual(live.root);
    // What was typed next does not melt into it.
    type(s, 'New');
    s.undo();
    s.undo();
    expect(s.getState().page!.root).toEqual(draft);
  });

  it('turns one tree into another, whatever moved, came or went', () => {
    const { root } = fresh();
    const block = (id: string, children: Node[] = []): Node => ({ id, kind: 'section', props: {}, children }) as Node;
    const [first, ...rest] = root.children;
    const next = { ...root, style: { color: '#123456' }, children: [block('a', [block('b')]), ...rest.reverse(), { ...first!, children: first!.children.slice(1) }] } as Node;
    expect(applyPatch(root, patchTo(root, next))).toEqual(next);
    expect(applyPatch(next, patchTo(next, root))).toEqual({ ...root, style: {} });
    expect(patchTo(root, structuredClone(root))).toEqual([]);
  });

  it('gives up older steps when it does not fit into one', () => {
    const s = createStore(false, null);
    s.load(fresh());
    type(s, 'Mine');
    const many = Array.from({ length: 300 }, (_, i) => ({ id: `m${i}`, kind: 'text', props: { text: 'x' }, children: [] })) as Node[];
    const page = s.getState().page!;
    expect(s.replace({ ...page, root: { ...page.root, children: many } })).toBe(false);
    expect(s.canUndo()).toBe(false);
  });

  it('asks the server to take its own change back, and to do it again', () => {
    const takeBack = vi.fn();
    const save = vi.fn();
    const s = enableEditing(createDoc(), { save, takeBack });
    const page = { ...fresh(), siteId: 'site' };
    s.load(page);
    s.replace({ ...page, root: applyPatch(page.root, [{ op: 'set', id: 'hero-title', prop: 'text', value: 'Live' }]) }, 'change');
    expect(save).not.toHaveBeenCalled();
    s.undo();
    expect(takeBack).toHaveBeenLastCalledWith('change', false, expect.any(Function));
    expect(save).not.toHaveBeenCalled();
    takeBack.mock.calls[0]![2]();
    expect(save).toHaveBeenLastCalledWith([{ op: 'set', id: 'hero-title', prop: 'text', value: 'Make something quiet.' }]);
    save.mockClear();
    s.redo();
    expect(takeBack).toHaveBeenLastCalledWith('change', true, expect.any(Function));
    s.undo();
    expect(takeBack).toHaveBeenCalledTimes(3);
    expect(save).not.toHaveBeenCalled();
  });

  it('is a step of its own when only the name differs, and none when nothing does', () => {
    const takeBack = vi.fn();
    const save = vi.fn();
    const s = enableEditing(createDoc(), { save, takeBack });
    const page = { ...fresh(), siteId: 'site' };
    s.load(page);
    type(s, 'My important words');
    save.mockClear();
    const written = s.getState().page!;
    // The server had nothing to change: Undo is still about the typing.
    const typed = s.lastStep();
    expect(s.replace({ ...written })).toBe(false);
    expect(s.lastStep()).toBe(typed);
    expect(s.replace({ ...written, name: 'Contact' }, 'change')).toBe(true);
    s.undo();
    expect(takeBack).toHaveBeenCalledWith('change', false, expect.any(Function));
    expect(s.getState().page!.root).toEqual(written.root);
    expect(s.lastStep()).toBe(typed);
    takeBack.mock.calls[0]![2]();
    expect(save).not.toHaveBeenCalled();
  });
});

describe('applyPatch', () => {
  it('is pure', () => {
    const root = fresh().root;
    const copy = structuredClone(root);
    const next = applyPatch(root, [{ op: 'set', id: 'hero-sub', prop: 'text', value: 'x' }]);
    expect(root).toEqual(copy);
    expect(next).not.toBe(root);
    expect(next.children[1]).toBe(root.children[1]); // untouched branch shared
  });

  it('inserts at an index and rejects out of range', () => {
    const root = fresh().root;
    const node: Node = { id: 'n1', kind: 'text', props: { text: '' }, children: [] };
    expect(ids(findNode(applyPatch(root, [{ op: 'insert', parent: 'hero', index: 1, node }]), 'hero')!)).toEqual([
      'hero-title', 'n1', 'hero-sub', 'hero-cta',
    ]);
    expect(() => applyPatch(root, [{ op: 'insert', parent: 'root', index: 99, node }])).toThrow();
  });

  it('rejects duplicate ids and unknown parents', () => {
    const root = fresh().root;
    const dup: Node = { id: 'hero', kind: 'text', props: { text: '' }, children: [] };
    expect(() => applyPatch(root, [{ op: 'insert', parent: 'root', index: 0, node: dup }])).toThrow();
    expect(() => applyPatch(root, [{ op: 'insert', parent: 'zz', index: 0, node: { ...dup, id: 'q' } }])).toThrow();
  });

  it('rejects duplicate ids in an inserted subtree', () => {
    const root = fresh().root;
    const childExists: Node = {
      id: 'wrap',
      kind: 'section',
      props: { padding: 0 },
      children: [{ id: 'hero', kind: 'text', props: { text: 'x' }, children: [] }],
    };
    expect(() => applyPatch(root, [{ op: 'insert', parent: 'root', index: 0, node: childExists }])).toThrow();
    const innerDup: Node = {
      id: 'wrap',
      kind: 'section',
      props: { padding: 0 },
      children: [
        { id: 'a', kind: 'text', props: { text: 'x' }, children: [] },
        { id: 'a', kind: 'text', props: { text: 'y' }, children: [] },
      ],
    };
    expect(() => applyPatch(root, [{ op: 'insert', parent: 'root', index: 0, node: innerDup }])).toThrow();
    expect(subtreeIds(root)).toEqual(['root', 'hero', 'hero-title', 'hero-sub', 'hero-cta', 'footer', 'footer-text']);
  });

  it('rejects an inserted node with extra keys', () => {
    const root = fresh().root;
    const extra = { id: 'n1', kind: 'text' as const, props: { text: '' }, children: [] as Node[], evil: 'x'.repeat(1000) };
    expect(() => applyPatch(root, [{ op: 'insert', parent: 'root', index: 0, node: extra as Node }])).toThrow();
  });

  it('removes a subtree but not the root', () => {
    const root = fresh().root;
    const next = applyPatch(root, [{ op: 'remove', id: 'hero' }]);
    expect(findNode(next, 'hero-title')).toBeUndefined();
    expect(() => applyPatch(root, [{ op: 'remove', id: 'root' }])).toThrow();
  });

  it('moves between parents and reorders', () => {
    const root = fresh().root;
    const a = applyPatch(root, [{ op: 'move', id: 'hero-cta', parent: 'footer', index: 0 }]);
    expect(ids(findNode(a, 'footer')!)).toEqual(['hero-cta', 'footer-text']);
    expect(ids(findNode(a, 'hero')!)).toEqual(['hero-title', 'hero-sub']);
    const b = applyPatch(root, [{ op: 'move', id: 'footer', parent: 'root', index: 0 }]);
    expect(ids(b)).toEqual(['footer', 'hero']);
  });

  it('refuses to move a node into its own subtree', () => {
    expect(() => applyPatch(fresh().root, [{ op: 'move', id: 'hero', parent: 'hero-title', index: 0 }])).toThrow();
  });

  it('is atomic: a failing op leaves the store unchanged', () => {
    const s = createStore();
    s.load(fresh());
    const before = s.getState();
    expect(() =>
      s.apply([
        { op: 'set', id: 'hero-sub', prop: 'text', value: 'x' },
        { op: 'remove', id: 'missing' },
      ]),
    ).toThrow();
    expect(s.getState()).toBe(before);
  });
});

describe('viewer gate', () => {
  it('allows nothing until the permissions are known, so apply is blocked', () => {
    expect(canEdit()).toBe(false);
    store.load(fresh());
    store.apply([{ op: 'set', id: 'hero-title', prop: 'text', value: 'nope' }]);
    expect(findNode(store.getState().page!.root, 'hero-title')?.props).toMatchObject({
      text: 'Make something quiet.',
    });
  });

  it('blocks apply, undo and redo on the live store', () => {
    const host = globalThis.__gesso;
    expect(host).toBeTruthy();
    if (!host) return;
    const prev = host.permissions;
    enableEditing(store, { guarded: true });
    try {
      host.permissions = ['edit'];
      store.load(fresh());
      store.apply([{ op: 'set', id: 'hero-title', prop: 'text', value: 'yes' }]);
      expect(title(store)).toBe('yes');
      expect(store.canUndo()).toBe(true);
      host.permissions = ['comment'];
      expect(canEdit()).toBe(false);
      store.load(fresh());
      store.apply([{ op: 'set', id: 'hero-title', prop: 'text', value: 'nope' }]);
      expect(findNode(store.getState().page!.root, 'hero-title')?.props).toMatchObject({
        text: 'Make something quiet.',
      });
      expect(store.canUndo()).toBe(false);
      expect(store.canRedo()).toBe(false);
    } finally {
      host.permissions = prev;
    }
  });

  it('replacePage keeps publish metadata from the API object', () => {
    const host = globalThis.__gesso;
    expect(host).toBeTruthy();
    if (!host) return;
    const raw = { ...fresh(), siteId: 'site_1', standing: { ...NEW, public: true } };
    expect(host.replacePage(raw)).toBe(true);
    expect(store.getState().page).toMatchObject({
      id: 'page_home',
      siteId: 'site_1',
      standing: { ...NEW, public: true },
    });
    expect(host.replacePage({ id: 'x' })).toBe(false);
  });
});
