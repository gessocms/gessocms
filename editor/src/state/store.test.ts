import { describe, expect, it, vi } from 'vitest';
import { fixturePage } from '../api/fixtures';
import { applyPatch, findNode, subtreeIds } from './patch';
import { createStore, store } from './store';
import { canEdit } from './role';
import './index';
import type { Node } from './types';

const fresh = () => structuredClone(fixturePage);
const ids = (n: { children: { id: string }[] }) => n.children.map((c) => c.id);

describe('store', () => {
  it('records publish state without clearing undo', () => {
    const s = createStore();
    s.load(fresh());
    s.apply([{ op: 'set', id: 'hero-title', prop: 'text', value: 'Hi' }]);
    s.setPublished(s.getState().page!.id, 5);
    expect(s.getState().page?.publishedAt).toBe(5);
    expect(s.getState().page?.hasUnpublishedEdits).toBe(false);
    expect(s.canUndo()).toBe(true);
    s.apply([{ op: 'set', id: 'hero-title', prop: 'text', value: 'Again' }]);
    expect(s.getState().page?.hasUnpublishedEdits).toBe(true);
    s.setPublished(s.getState().page!.id, 6);
    expect(s.getState().page?.hasUnpublishedEdits).toBe(false);
    s.setPublished('other', null);
    expect(s.getState().page?.publishedAt).toBe(6);
    s.undo();
    expect(s.getState().page?.publishedAt).toBe(6);
  });

  it('loads a fixture page', () => {
    const s = createStore();
    s.load(fresh());
    expect(s.getState().page?.name).toBe('Home');
    expect(s.getState().selection).toBeNull();
  });

  it('renames the open page only', () => {
    const s = createStore();
    s.load(fresh());
    s.rename(s.getState().page!.id, 'Welcome');
    expect(s.getState().page?.name).toBe('Welcome');
    s.rename('other', 'Nope');
    expect(s.getState().page?.name).toBe('Welcome');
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

  it('keeps a patch as one undo step without persisting or clearing earlier edits', async () => {
    const calls: string[] = [];
    vi.stubGlobal('fetch', async (input: string) => {
      calls.push(String(input));
      return { ok: true };
    });
    try {
      const s = createStore();
      s.load({ ...fresh(), siteId: 'site_1' });
      s.apply([{ op: 'set', id: 'hero-title', prop: 'text', value: 'User edit' }]);
      await Promise.resolve();
      expect(calls).toHaveLength(1);
      s.applyKept([{ op: 'set', id: 'hero-title', prop: 'text', value: 'Kept heading' }]);
      expect(calls).toHaveLength(1);
      expect(findNode(s.getState().page!.root, 'hero-title')?.props).toMatchObject({ text: 'Kept heading' });
      expect(s.canUndo()).toBe(true);
      s.undo();
      expect(findNode(s.getState().page!.root, 'hero-title')?.props).toMatchObject({ text: 'User edit' });
      await vi.waitFor(() => expect(calls).toHaveLength(2));
      s.undo();
      expect(findNode(s.getState().page!.root, 'hero-title')?.props).toMatchObject({
        text: 'Make something quiet.',
      });
      expect(s.canUndo()).toBe(false);
    } finally {
      vi.unstubAllGlobals();
    }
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
  it('defaults to a viewer so apply is blocked until a role is confirmed', () => {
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
    const prev = host.role;
    try {
      host.role = 'viewer';
      expect(canEdit()).toBe(false);
      store.load(fresh());
      store.apply([{ op: 'set', id: 'hero-title', prop: 'text', value: 'nope' }]);
      expect(findNode(store.getState().page!.root, 'hero-title')?.props).toMatchObject({
        text: 'Make something quiet.',
      });
      expect(store.canUndo()).toBe(false);
      expect(store.canRedo()).toBe(false);
    } finally {
      host.role = prev;
    }
  });

  it('replacePage keeps publish metadata from the API object', () => {
    const host = globalThis.__gesso;
    expect(host).toBeTruthy();
    if (!host) return;
    const raw = { ...fresh(), siteId: 'site_1', publishedAt: 9, hasUnpublishedEdits: true };
    expect(host.replacePage(raw)).toBe(true);
    expect(store.getState().page).toMatchObject({
      id: 'page_home',
      siteId: 'site_1',
      publishedAt: 9,
      hasUnpublishedEdits: true,
    });
    expect(host.replacePage({ id: 'x' })).toBe(false);
  });
});
