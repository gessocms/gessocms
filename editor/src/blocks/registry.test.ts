import { describe, expect, it } from 'vitest';
import source from '../../../crates/gesso-core/src/blocks.json';
import type { Node } from '../state/types';
import { hasValidProps } from '../state/guards';
import { makeBlock } from '../layers/blocks';
import { CHOICES } from './menu';
import { BLOCK_KINDS, blockName, blockOf, type BlockKind } from './registry';

type Same<A, B> = [A] extends [B] ? ([B] extends [A] ? true : false) : false;
type Source = typeof source;
/** Every block can stand in a shared part and say there what pages may change. That is no property of its own. */
type PropsOf<K extends BlockKind> = Omit<Extract<Node, { kind: K }>['props'], 'shared'>;
/** Fails `npm run lint` while the type `Node` and the registry name different blocks or properties. */
const kinds: Same<BlockKind, keyof Source> = true;
const props: { [K in BlockKind]: Same<Exclude<keyof PropsOf<K>, 'classes'>, keyof Source[K]['props']> } = {
  heading: true,
  text: true,
  button: true,
  link: true,
  image: true,
  embed: true,
  video: true,
  icon: true,
  divider: true,
  accordion: true,
  form: true,
  logo: true,
  menu: true,
  modes: true,
  languages: true,
  columns: true,
  'button-group': true,
  gallery: true,
  'social-links': true,
  section: true,
  container: true,
  list: true,
  quote: true,
  table: true,
  tabs: true,
  code: true,
  audio: true,
  spacer: true,
  breadcrumbs: true,
  contents: true,
  search: true,
  'collection-list': true,
  part: true,
  addon: true,
};

describe('the registry of blocks', () => {
  it('reads which properties a block has to have', () => {
    expect(blockOf('heading')?.props).toMatchObject({ text: { type: 'text', required: true }, look: { type: 'look', required: false } });
    expect(blockOf('divider')?.props).toEqual({});
    expect(blockOf('nothing')).toBeUndefined();
  });

  it('names the blocks and properties that the editor knows', () => {
    expect(kinds).toBe(true);
    expect(Object.keys(props).sort()).toEqual([...BLOCK_KINDS].sort());
  });

  it('starts every block as one that can be saved', () => {
    expect(new Set(CHOICES.map(({ id }) => id)).size).toBe(CHOICES.length);
    for (const { id, kind, name, start } of CHOICES) {
      const made = makeBlock(kind, undefined, start);
      expect([made, ...made.children].every(hasValidProps), id).toBe(true);
      expect([name, blockName(kind)]).not.toContain('');
      // Two of them share nothing that an edit of one could change in the other.
      expect(makeBlock(kind, undefined, start).style ?? null, id).not.toBe(made.style);
    }
  });
});
