import { describe, expect, it } from 'vitest';
import { fixturePage } from '../../api/fixtures';
import { applyPatch, findNode } from '../../state/patch';
import type { Patch } from '../../state/types';
import { previewOutcome, previewTree } from './previewTree';

const proposal: Patch = [{ op: 'set', id: 'hero-sub', prop: 'text', value: 'Proposed' }];

describe('previewTree', () => {
  it('rebuilds from the live page so a manual edit stays visible', () => {
    const original = fixturePage.root;
    const live = applyPatch(original, [{ op: 'set', id: 'hero-title', prop: 'text', value: 'Manual' }]);
    const preview = previewTree(live, proposal, applyPatch);
    expect(findNode(preview, 'hero-title')?.props).toMatchObject({ text: 'Manual' });
    expect(findNode(preview, 'hero-sub')?.props).toMatchObject({ text: 'Proposed' });
    const frozen = previewTree(original, proposal, applyPatch);
    expect(findNode(frozen, 'hero-title')?.props).toMatchObject({ text: 'Make something quiet.' });
  });

  it('throws when the patch no longer applies', () => {
    const root = applyPatch(fixturePage.root, [{ op: 'remove', id: 'hero-sub' }]);
    expect(() => previewTree(root, proposal, applyPatch)).toThrow();
  });

  it('reports a conflict when a manual edit makes the proposal not apply', () => {
    const root = applyPatch(fixturePage.root, [{ op: 'remove', id: 'hero-sub' }]);
    const outcome = previewOutcome(root, proposal, applyPatch);
    expect(outcome).toEqual({ ok: false });
    const live = previewOutcome(fixturePage.root, proposal, applyPatch);
    expect(live.ok).toBe(true);
  });
});
