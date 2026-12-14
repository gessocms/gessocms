import { describe, expect, it, vi } from 'vitest';
import { finishEditQueue, startEditQueue } from './editQueue';

describe('edit queue', () => {
  it('replays inline edits collected before edit.js loads', () => {
    const h: { applyTextEdit?: (id: string, text: string) => void } = {};
    const pending = startEditQueue(h);
    h.applyTextEdit?.('hero-title', 'Hello');
    h.applyTextEdit?.('hero-title', 'Hello there');
    const apply = vi.fn();
    expect(finishEditQueue(h, pending, apply)).toBe(true);
    expect(apply).toHaveBeenCalledTimes(2);
    expect(apply).toHaveBeenNthCalledWith(1, 'hero-title', 'Hello');
    expect(apply).toHaveBeenNthCalledWith(2, 'hero-title', 'Hello there');
    expect(h.applyTextEdit).toBe(apply);
  });

  it('does not install a missing apply function', () => {
    const h: { applyTextEdit?: (id: string, text: string) => void } = {};
    const pending = startEditQueue(h);
    h.applyTextEdit?.('n1', 'x');
    expect(finishEditQueue(h, pending, undefined)).toBe(false);
    expect(pending).toEqual([['n1', 'x']]);
  });
});
