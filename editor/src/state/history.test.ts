import { beforeEach, describe, expect, it, vi } from 'vitest';
import { fixturePage } from '../api/fixtures';
import { isNode } from './guards';
import {
  invertPatch,
  pushHistory,
  readHistory,
  treeStamp,
  writeHistory,
  MAX_HISTORY,
  MAX_HISTORY_BYTES,
  type ChangePair,
  type HistoryStore,
} from './history';
import { applyPatch, findNode, validateNode, MAX_OPS, MAX_NODES, MAX_STRING_LEN } from './patch';
import { createStore } from './store';
import type { Node, Op, Patch } from './types';

beforeEach(() => {
  try {
    sessionStorage.clear();
  } catch {
    /* node */
  }
});

const fresh = () => structuredClone(fixturePage);
const textNode = (id: string, text = ''): Node => ({
  id,
  kind: 'text',
  props: { text },
  children: [],
});

function identity(root: Node, patch: Patch) {
  const { inverse, next } = invertPatch(root, patch);
  expect(next).toEqual(applyPatch(root, patch));
  expect(applyPatch(next, inverse)).toEqual(root);
}

describe('invertPatch', () => {
  it('set + inverse restores the original tree and returns next', () => {
    identity(fresh().root, [{ op: 'set', id: 'hero-title', prop: 'text', value: 'Hi' }]);
  });

  it('insert, remove, move, set_content + inverse are identity', () => {
    identity(fresh().root, [{ op: 'insert', parent: 'hero', index: 1, node: textNode('n1', 'x') }]);
    identity(fresh().root, [{ op: 'remove', id: 'hero-sub' }]);
    identity(fresh().root, [{ op: 'move', id: 'hero-cta', parent: 'footer', index: 0 }]);
    identity(fresh().root, [{ op: 'set_content', id: 'hero', content: 'note' }]);
  });

  it('rejects more than MAX_OPS even via invertPatch', () => {
    const patch: Patch = Array.from({ length: MAX_OPS + 1 }, () => ({
      op: 'set' as const,
      id: 'hero-title',
      prop: 'text' as const,
      value: 'x',
    }));
    expect(() => invertPatch(fresh().root, patch)).toThrow(/too many ops/);
    const s = createStore();
    s.load(fresh());
    expect(() => s.apply(patch)).toThrow(/too many ops/);
  });

  it('random valid patches plus inverse are identity', () => {
    let seed = 0xc0ffee;
    const nextRand = () => {
      seed = Math.imul(seed, 1664525) + 1013904223;
      return seed >>> 0;
    };
    const pick = (n: number) => nextRand() % n;
    const walk = (n: Node, out: Node[]) => {
      out.push(n);
      n.children.forEach((c) => walk(c, out));
    };
    for (let i = 0; i < 80; i++) {
      const root = fresh().root;
      const nodes: Node[] = [];
      walk(root, nodes);
      const kind = pick(5);
      let patch: Patch = [];
      if (kind === 0) {
        const parent = nodes[pick(nodes.length)];
        patch = [
          { op: 'insert', parent: parent.id, index: pick(parent.children.length + 1), node: textNode(`x${nextRand()}`, 'x') },
        ];
      } else if (kind === 1) {
        const node = nodes[1 + pick(nodes.length - 1)];
        patch = [{ op: 'remove', id: node.id }];
      } else if (kind === 2) {
        const node = nodes[1 + pick(nodes.length - 1)];
        const dest = nodes[pick(nodes.length)];
        if (node.id === dest.id || findNode(node, dest.id)) continue;
        const sameParent = dest.children.some((c) => c.id === node.id);
        const max = dest.children.length + (sameParent ? 0 : 1);
        patch = [{ op: 'move', id: node.id, parent: dest.id, index: pick(max) }];
      } else if (kind === 3) {
        const texts = nodes.filter((n) => n.kind === 'heading' || n.kind === 'text');
        patch = [{ op: 'set', id: texts[pick(texts.length)].id, prop: 'text', value: `v${pick(100)}` }];
      } else {
        patch = [{ op: 'set_content', id: nodes[pick(nodes.length)].id, content: `c${pick(100)}` }];
      }
      identity(root, patch);
    }
  });
});

describe('validateNode', () => {
  it('rejects bad ids, proto props, and trees past MAX_DEPTH', () => {
    const root = fresh().root;
    expect(() =>
      applyPatch(root, [{ op: 'insert', parent: 'root', index: 0, node: textNode('bad id', 'x') }]),
    ).toThrow();
    const proto = textNode('z', 'x');
    Object.defineProperty(proto.props, 'constructor', { value: 1, enumerable: true });
    expect(() => applyPatch(root, [{ op: 'insert', parent: 'root', index: 0, node: proto }])).toThrow();
    let deep: Node = textNode('leaf', 'x');
    for (let i = 0; i < 40; i++) {
      deep = { id: `s${i}`, kind: 'section', props: { padding: 0 }, children: [deep] };
    }
    expect(() => applyPatch(root, [{ op: 'insert', parent: 'root', index: 0, node: deep }])).toThrow();
    expect(() => validateNode(textNode('ok', 'x'))).not.toThrow();
  });

  it('rejects extra keys and non-string content on insert', () => {
    const root = fresh().root;
    const extra = { ...textNode('e1', 'x'), evil: 'x'.repeat(100_000) } as unknown as Node;
    expect(() => applyPatch(root, [{ op: 'insert', parent: 'root', index: 0, node: extra }])).toThrow();
    const badContent = { ...textNode('e2', 'x'), content: { a: 1 } } as unknown as Node;
    expect(() => applyPatch(root, [{ op: 'insert', parent: 'root', index: 0, node: badContent }])).toThrow();
  });

  it('rejects set_content unless content is a string or null', () => {
    const root = fresh().root;
    const bad = (content: unknown) =>
      applyPatch(root, [{ op: 'set_content', id: 'hero', content } as Op]);
    expect(() => bad(1)).toThrow();
    expect(() => bad({ a: 1 })).toThrow();
    expect(() => bad(['x'])).toThrow();
    expect(applyPatch(root, [{ op: 'set_content', id: 'hero', content: 'ok' }]).children[0].content).toBe('ok');
    expect(applyPatch(root, [{ op: 'set_content', id: 'hero', content: null }]).children[0].content).toBeUndefined();
  });

  it('isNode rejects content longer than MAX_STRING_LEN', () => {
    expect(isNode({ ...textNode('ok'), content: 'x'.repeat(MAX_STRING_LEN) })).toBe(true);
    expect(isNode({ ...textNode('big'), content: 'x'.repeat(MAX_STRING_LEN + 1) })).toBe(false);
  });

  it('rejects an insert that would exceed MAX_NODES for the whole tree', () => {
    const bush = (prefix: string, depth: number): Node =>
      depth === 0
        ? textNode(prefix)
        : {
            id: prefix,
            kind: 'section',
            props: { padding: 0 },
            children: Array.from({ length: 8 }, (_, i) => bush(`${prefix}_${i}`, depth - 1)),
          };
    expect(() => applyPatch(fresh().root, [{ op: 'insert', parent: 'root', index: 0, node: bush('w', 4) }])).toThrow(
      /tree too large/,
    );
    expect(MAX_NODES).toBe(4096);
  });

  it('rejects insert under a parent already at MAX_DEPTH', () => {
    let root = fresh().root;
    root = applyPatch(root, [
      { op: 'insert', parent: 'root', index: 0, node: { id: 'd0', kind: 'section', props: { padding: 0 }, children: [] } },
    ]);
    for (let i = 1; i <= 31; i++) {
      root = applyPatch(root, [
        { op: 'insert', parent: `d${i - 1}`, index: 0, node: { id: `d${i}`, kind: 'section', props: { padding: 0 }, children: [] } },
      ]);
    }
    expect(() => applyPatch(root, [{ op: 'insert', parent: 'd31', index: 0, node: textNode('x') }])).toThrow(/tree too deep/);
  });

  it('rejects unset of a required prop', () => {
    expect(() => applyPatch(fresh().root, [{ op: 'unset', id: 'hero-title', prop: 'text' }])).toThrow();
  });
});

describe('history stack', () => {
  it('undo then redo restores a set', () => {
    const s = createStore();
    s.load(fresh());
    s.apply([{ op: 'set', id: 'hero-title', prop: 'text', value: 'Hi' }]);
    expect(s.canUndo()).toBe(true);
    s.undo();
    expect(findNode(s.getState().page!.root, 'hero-title')?.props).toMatchObject({
      text: 'Make something quiet.',
    });
    expect(s.canUndo()).toBe(false);
    expect(s.canRedo()).toBe(true);
    s.redo();
    expect(findNode(s.getState().page!.root, 'hero-title')?.props).toMatchObject({ text: 'Hi' });
  });

  it('a new apply after undo drops redo', () => {
    const s = createStore();
    s.load(fresh());
    s.apply([{ op: 'set', id: 'hero-title', prop: 'text', value: 'A' }]);
    s.undo();
    s.apply([{ op: 'set', id: 'hero-title', prop: 'text', value: 'B' }]);
    expect(s.canRedo()).toBe(false);
    s.undo();
    expect(findNode(s.getState().page!.root, 'hero-title')?.props).toMatchObject({
      text: 'Make something quiet.',
    });
  });

  it('coalesces consecutive sets on the same prop within 1s and the same selection', () => {
    vi.useFakeTimers();
    vi.setSystemTime(0);
    const s = createStore();
    s.load(fresh());
    s.apply([{ op: 'set', id: 'hero-title', prop: 'text', value: 'H' }]);
    vi.setSystemTime(200);
    s.apply([{ op: 'set', id: 'hero-title', prop: 'text', value: 'Hi' }]);
    s.undo();
    expect(findNode(s.getState().page!.root, 'hero-title')?.props).toMatchObject({
      text: 'Make something quiet.',
    });
    expect(s.canUndo()).toBe(false);
    vi.useRealTimers();
  });

  it('does not coalesce after 1s or across a selection change', () => {
    vi.useFakeTimers();
    vi.setSystemTime(0);
    const s = createStore();
    s.load(fresh());
    s.apply([{ op: 'set', id: 'hero-title', prop: 'text', value: 'A' }]);
    vi.setSystemTime(1500);
    s.apply([{ op: 'set', id: 'hero-title', prop: 'text', value: 'B' }]);
    s.undo();
    expect(findNode(s.getState().page!.root, 'hero-title')?.props).toMatchObject({ text: 'A' });
    s.undo();
    expect(findNode(s.getState().page!.root, 'hero-title')?.props).toMatchObject({
      text: 'Make something quiet.',
    });

    const t = createStore();
    t.load(fresh());
    vi.setSystemTime(0);
    t.select('hero-title');
    t.apply([{ op: 'set', id: 'hero-title', prop: 'text', value: 'A' }]);
    t.select('hero-sub');
    t.apply([{ op: 'set', id: 'hero-title', prop: 'text', value: 'B' }]);
    t.undo();
    expect(findNode(t.getState().page!.root, 'hero-title')?.props).toMatchObject({ text: 'A' });
    vi.useRealTimers();
  });

  it('stops coalescing 5s after the first edit even if typing continues', () => {
    vi.useFakeTimers();
    vi.setSystemTime(0);
    const s = createStore();
    s.load(fresh());
    s.apply([{ op: 'set', id: 'hero-title', prop: 'text', value: '0' }]);
    for (let t = 100; t <= 5100; t += 100) {
      vi.setSystemTime(t);
      s.apply([{ op: 'set', id: 'hero-title', prop: 'text', value: String(t) }]);
    }
    s.undo();
    expect(findNode(s.getState().page!.root, 'hero-title')?.props).not.toMatchObject({
      text: 'Make something quiet.',
    });
    s.undo();
    expect(findNode(s.getState().page!.root, 'hero-title')?.props).toMatchObject({
      text: 'Make something quiet.',
    });
    vi.useRealTimers();
  });

  it('does not coalesce different ops', () => {
    const s = createStore();
    s.load(fresh());
    s.apply([{ op: 'set', id: 'hero-title', prop: 'text', value: 'Hi' }]);
    s.apply([{ op: 'set', id: 'hero-sub', prop: 'text', value: 'x' }]);
    s.undo();
    expect(findNode(s.getState().page!.root, 'hero-title')?.props).toMatchObject({ text: 'Hi' });
  });

  it('caps the undo stack by count and by bytes', () => {
    let undo: ChangePair[] = [];
    for (let i = 0; i < MAX_HISTORY + 5; i++) {
      const patch: Patch = [{ op: 'set', id: 'hero-title', prop: 'text', value: String(i) }];
      undo = pushHistory(undo, { patch, inverse: patch, at: i * 2000, since: i * 2000, selection: null }, null);
    }
    expect(undo.length).toBe(MAX_HISTORY);

    const big = 'x'.repeat(20_000);
    let bytes: ChangePair[] = [];
    for (let i = 0; i < 20; i++) {
      const patch: Patch = [{ op: 'insert', parent: 'root', index: 0, node: textNode(`n${i}`, big) }];
      bytes = pushHistory(
        bytes,
        { patch, inverse: [{ op: 'remove', id: `n${i}` }], at: i * 2000, since: i * 2000, selection: null },
        null,
      );
    }
    const weight = (p: ChangePair) => JSON.stringify(p.patch).length + JSON.stringify(p.inverse).length;
    expect(bytes.reduce((n, p) => n + weight(p), 0)).toBeLessThanOrEqual(MAX_HISTORY_BYTES);
    expect(bytes.length).toBeLessThan(20);
  });

  it('keeps the newest undo entry when it alone exceeds the byte budget', () => {
    const older: ChangePair = {
      patch: [{ op: 'set', id: 'hero-title', prop: 'text', value: 'old' }],
      inverse: [{ op: 'set', id: 'hero-title', prop: 'text', value: 'orig' }],
      at: 0,
      since: 0,
      selection: null,
    };
    const huge = 'x'.repeat(MAX_HISTORY_BYTES);
    const newest: ChangePair = {
      patch: [{ op: 'set', id: 'hero-title', prop: 'text', value: huge }],
      inverse: [{ op: 'set', id: 'hero-title', prop: 'text', value: 'old' }],
      at: 2000,
      since: 2000,
      selection: null,
    };
    const undo = pushHistory([older], newest, null);
    expect(undo).toEqual([newest]);
  });

  it('load clears history', () => {
    const s = createStore();
    s.load(fresh());
    s.apply([{ op: 'set', id: 'hero-title', prop: 'text', value: 'Hi' }]);
    s.load(fresh());
    expect(s.canUndo()).toBe(false);
    expect(s.canRedo()).toBe(false);
  });

  it('drops the undo stack if the inverse no longer applies', () => {
    const s = createStore();
    s.load(fresh());
    s.apply([{ op: 'set', id: 'hero-title', prop: 'text', value: 'Hi' }]);
    s.getState().page!.root = textNode('other', 'x');
    s.undo();
    expect(s.canUndo()).toBe(false);
    expect(s.canRedo()).toBe(false);
  });
});

function memoryStore(): HistoryStore & { data: Map<string, string> } {
  const data = new Map<string, string>();
  return {
    data,
    getItem: (k) => data.get(k) ?? null,
    setItem: (k, v) => {
      data.set(k, v);
    },
    removeItem: (k) => {
      data.delete(k);
    },
  };
}

describe('session history', () => {
  it('restores bounded undo/redo for the same page tree after reload', () => {
    const mem = memoryStore();
    const a = createStore(false, mem);
    const page = fresh();
    a.load(page);
    a.apply([{ op: 'set', id: 'hero-title', prop: 'text', value: 'Hi' }]);
    a.apply([{ op: 'set', id: 'hero-sub', prop: 'text', value: 'There' }]);
    a.undo();
    expect(a.canUndo()).toBe(true);
    expect(a.canRedo()).toBe(true);

    const b = createStore(false, mem);
    b.load(structuredClone(a.getState().page!));
    expect(b.canUndo()).toBe(true);
    expect(b.canRedo()).toBe(true);
    b.redo();
    expect(findNode(b.getState().page!.root, 'hero-sub')?.props).toMatchObject({ text: 'There' });
    b.undo();
    b.undo();
    expect(findNode(b.getState().page!.root, 'hero-title')?.props).toMatchObject({
      text: 'Make something quiet.',
    });
    expect(b.canUndo()).toBe(false);
  });

  it('does not restore history when the tree fingerprint no longer matches', () => {
    const mem = memoryStore();
    const a = createStore(false, mem);
    a.load(fresh());
    a.apply([{ op: 'set', id: 'hero-title', prop: 'text', value: 'Hi' }]);
    const b = createStore(false, mem);
    b.load(fresh());
    expect(b.canUndo()).toBe(false);
    expect(b.canRedo()).toBe(false);
  });

  it('keys history by page id and flushes the previous page on switch', () => {
    const mem = memoryStore();
    const a = createStore(false, mem);
    const home = fresh();
    a.load(home);
    a.apply([{ op: 'set', id: 'hero-title', prop: 'text', value: 'Hi' }]);
    const other = { ...fresh(), id: 'page_other' };
    a.load(other);
    expect(a.canUndo()).toBe(false);
    a.apply([{ op: 'set', id: 'hero-title', prop: 'text', value: 'Other' }]);

    const b = createStore(false, mem);
    b.load(structuredClone({ ...home, root: applyPatch(home.root, [{ op: 'set', id: 'hero-title', prop: 'text', value: 'Hi' }]) }));
    expect(b.canUndo()).toBe(true);
    b.undo();
    expect(findNode(b.getState().page!.root, 'hero-title')?.props).toMatchObject({
      text: 'Make something quiet.',
    });
  });

  it('readHistory rejects a mismatched stamp and writeHistory removes empty stacks', () => {
    const mem = memoryStore();
    const root = fresh().root;
    const stamp = treeStamp(root);
    writeHistory(mem, 'page_home', stamp, [], []);
    expect(mem.data.size).toBe(0);
    writeHistory(
      mem,
      'page_home',
      stamp,
      [
        {
          patch: [{ op: 'set', id: 'hero-title', prop: 'text', value: 'Hi' }],
          inverse: [{ op: 'set', id: 'hero-title', prop: 'text', value: 'Make something quiet.' }],
          at: 1,
          since: 1,
          selection: null,
        },
      ],
      [],
    );
    expect(readHistory(mem, 'page_home', 'other')).toBeNull();
    expect(readHistory(mem, 'page_home', stamp)?.undo).toHaveLength(1);
  });
});
