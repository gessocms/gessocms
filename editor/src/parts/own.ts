import { blockOf, type BlockKind } from '../blocks/registry';
import type { Node, OwnWords } from '../state/types';

export type OwnKey = 'text' | 'href' | 'src' | 'alt';

/** Something a page may say itself in a shared part. */
export interface OwnField {
  /** Id of the block in the part. */
  id: string;
  key: OwnKey;
  kind: BlockKind;
  /** What the part says. */
  shared: string;
  /** The words are formatted text. */
  rich: boolean;
}

const KEYS: readonly OwnKey[] = ['href', 'src', 'alt'];

/** The words, links and pictures of a part, from top to bottom. What shows a field of a post is left out. */
export function ownFields(blocks: Node[]): OwnField[] {
  return blocks.flatMap((node) => {
    const known = blockOf(node.kind);
    const inside = ownFields(node.children);
    // Ids with a dot belong to a part inside the part, which older sites can have.
    if (!known || node.kind === 'page' || node.binding || node.kind === 'part' || node.id.includes('.')) return inside;
    const kind: BlockKind = node.kind;
    const props = node.props as Record<string, unknown>;
    const field = (key: OwnKey, prop: string): OwnField[] =>
      Object.hasOwn(known.props, prop)
        ? [{ id: node.id, key, kind, shared: String(props[prop] ?? ''), rich: key === 'text' && props.rich === true }]
        : [];
    return [...(known.text ? field('text', known.text) : []), ...KEYS.flatMap((key) => field(key, key)), ...inside];
  });
}

/** `own` with one value more, or without it when it is empty: the page follows the part again. */
export function withOwn(own: OwnWords, { id, key }: Pick<OwnField, 'id' | 'key'>, value: string): OwnWords {
  const { [key]: _, ...rest } = own[id] ?? {};
  const next = value ? { ...rest, [key]: value } : rest;
  const { [id]: __, ...others } = own;
  return Object.keys(next).length ? { ...others, [id]: next } : others;
}
