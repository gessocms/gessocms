import { describe, expect, it } from 'vitest';
import source from '../../../crates/gesso-core/src/blocks.json';
import type { Node } from '../state/types';
import { hasValidProps } from '../state/guards';
import { makeBlock } from '../layers/blocks';
import { BLOCK_KINDS, blockName, OFFERED, type BlockKind } from './registry';

type Same<A, B> = [A] extends [B] ? ([B] extends [A] ? true : false) : false;
type Source = typeof source;
type PropsOf<K extends BlockKind> = Extract<Node, { kind: K }>['props'];
/** Fails `npm run lint` while the type `Node` and the registry name different blocks or properties. */
const kinds: Same<BlockKind, keyof Source> = true;
const props: { [K in BlockKind]: Same<keyof PropsOf<K>, keyof Source[K]['props']> } = {
  heading: true,
  text: true,
  button: true,
  link: true,
  image: true,
  embed: true,
  section: true,
  container: true,
  'collection-list': true,
  part: true,
};

describe('the registry of blocks', () => {
  it('names the blocks and properties that the editor knows', () => {
    expect(kinds).toBe(true);
    expect(Object.keys(props).sort()).toEqual([...BLOCK_KINDS].sort());
  });

  it('starts every block as one that can be saved', () => {
    for (const kind of OFFERED) {
      const made = makeBlock(kind);
      expect(hasValidProps(made), kind).toBe(true);
      expect(blockName(kind)).not.toBe('');
      // Two of them share nothing that an edit of one could change in the other.
      expect(makeBlock(kind).style ?? null, kind).not.toBe(made.style);
    }
  });
});
