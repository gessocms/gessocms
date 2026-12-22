import { describe, expect, it } from 'vitest';
import { fixturePage } from '../api/fixtures';
import { findNode, type Node } from '../state';
import { createStore } from '../state/edits';
import { applyPatch } from '../state/patch';
import { createLayerDrag, dropAnnounce, dropWhere, moveOp, siblingMoveOp } from './move';

const fresh = (): Node => structuredClone(fixturePage.root);
const ids = (n: { children: { id: string }[] }) => n.children.map((c) => c.id);

describe('moveOp', () => {
  it('reorders siblings before a target', () => {
    const root = fresh();
    const op = moveOp(root, 'hero-cta', 'hero-title', 'before');
    expect(op).toEqual({ op: 'move', id: 'hero-cta', parent: 'hero', index: 0 });
    expect(ids(findNode(applyPatch(root, [op!]), 'hero')!)).toEqual(['hero-cta', 'hero-title', 'hero-sub']);
  });

  it('reorders siblings after a target, adjusting the index after removal', () => {
    const root = fresh();
    const op = moveOp(root, 'hero-title', 'hero-sub', 'after');
    expect(op).toEqual({ op: 'move', id: 'hero-title', parent: 'hero', index: 1 });
    expect(ids(findNode(applyPatch(root, [op!]), 'hero')!)).toEqual(['hero-sub', 'hero-title', 'hero-cta']);
  });

  it('nests into a container', () => {
    const root = fresh();
    const op = moveOp(root, 'hero-cta', 'footer', 'inside');
    expect(op).toEqual({ op: 'move', id: 'hero-cta', parent: 'footer', index: 1 });
    const next = applyPatch(root, [op!]);
    expect(ids(findNode(next, 'footer')!)).toEqual(['footer-text', 'hero-cta']);
    expect(ids(findNode(next, 'hero')!)).toEqual(['hero-title', 'hero-sub']);
  });

  it('moves a section before its sibling via the store apply path', () => {
    const s = createStore();
    s.load(structuredClone(fixturePage));
    const op = moveOp(s.getState().page!.root, 'footer', 'hero', 'before');
    expect(op).toBeTruthy();
    s.apply([op!]);
    expect(ids(s.getState().page!.root)).toEqual(['footer', 'hero']);
  });

  it('refuses the root, self, nesting into a descendant, and inside a leaf', () => {
    const root = fresh();
    expect(moveOp(root, 'root', 'hero', 'after')).toBeNull();
    expect(moveOp(root, 'hero', 'hero', 'inside')).toBeNull();
    expect(moveOp(root, 'hero', 'hero-title', 'inside')).toBeNull();
    expect(moveOp(root, 'hero-cta', 'hero-title', 'inside')).toBeNull();
    expect(moveOp(root, 'hero-cta', 'hero-cta', 'after')).toBeNull();
  });

  it('is a no-op when dropping after the previous sibling', () => {
    const root = fresh();
    expect(moveOp(root, 'hero-sub', 'hero-title', 'after')).toBeNull();
  });
});

describe('siblingMoveOp', () => {
  it('moves a node before the previous sibling or after the next', () => {
    const root = fresh();
    expect(siblingMoveOp(root, 'hero-sub', 'up')).toEqual({ op: 'move', id: 'hero-sub', parent: 'hero', index: 0 });
    expect(siblingMoveOp(root, 'hero-title', 'down')).toEqual({ op: 'move', id: 'hero-title', parent: 'hero', index: 1 });
  });

  it('is a no-op at the ends of a sibling list', () => {
    const root = fresh();
    expect(siblingMoveOp(root, 'hero-title', 'up')).toBeNull();
    expect(siblingMoveOp(root, 'hero-cta', 'down')).toBeNull();
    expect(siblingMoveOp(root, 'root', 'up')).toBeNull();
  });
});

describe('dropWhere', () => {
  it('splits leaves in half and containers into before / inside / after', () => {
    expect(dropWhere('heading', 10, 40)).toBe('before');
    expect(dropWhere('heading', 30, 40)).toBe('after');
    expect(dropWhere('section', 5, 40)).toBe('before');
    expect(dropWhere('section', 20, 40)).toBe('inside');
    expect(dropWhere('section', 35, 40)).toBe('after');
    expect(dropWhere('collection-list', 20, 40)).toBe('inside');
  });
});

describe('dropAnnounce', () => {
  it('names sibling and container drop targets', () => {
    expect(dropAnnounce('before', 'heading')).toBe('Drop before heading');
    expect(dropAnnounce('after', 'text')).toBe('Drop after text');
    expect(dropAnnounce('inside', 'section')).toBe('Drop inside section');
    expect(dropAnnounce('inside', 'collection-list')).toBe('Drop inside collection list');
  });
});

describe('createLayerDrag', () => {
  it('applies sibling moves and announces', () => {
    const root = fresh();
    let current = root;
    const said: string[] = [];
    const applied: unknown[] = [];
    const drag = createLayerDrag({
      apply: (op) => {
        applied.push(op);
        current = applyPatch(current, [op]);
      },
      select: () => {},
      root: () => current,
      say: (msg) => said.push(msg),
    });
    drag.altMove('hero-sub', 'up');
    expect(applied).toEqual([{ op: 'move', id: 'hero-sub', parent: 'hero', index: 0 }]);
    expect(ids(findNode(current, 'hero')!)).toEqual(['hero-sub', 'hero-title', 'hero-cta']);
    drag.altMove('hero-title', 'down');
    expect(said).toEqual([]);
  });
});
