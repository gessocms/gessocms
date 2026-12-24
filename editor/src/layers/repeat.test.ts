import { describe, expect, it } from 'vitest';
import cases from '../../../crates/gesso-core/src/repeat.cases.json';
import { isNode } from '../state/guards';
import type { Node } from '../state/types';
import { alike, copyOf } from './repeat';

const node = (raw: unknown) => raw as Node;

describe('one more of the same', () => {
  it('is made as on the server', () => {
    for (const { from, copy } of cases.copies) {
      let n = 0;
      const made = copyOf(node(from), () => `n${++n}`);
      expect(made).toEqual(copy);
      expect(alike(node(from), made)).toBe(true);
      expect(isNode(copyOf(node(from)))).toBe(true);
    }
  });

  it.each(cases.likes)('knows what is alike: $why', ({ a, b, like }) => {
    expect(alike(node(a), node(b))).toBe(like);
    expect(alike(node(b), node(a))).toBe(like);
  });
});
