import { blockOf, type BlockKind } from '../blocks/registry';
import type { Node, OwnWords } from '../state/types';

export type OwnKey = 'text' | 'href' | 'src' | 'alt' | 'hidden';

/** Something a page may say itself in a shared part. */
export interface OwnField {
  /** Id of the block in the part. */
  id: string;
  key: OwnKey;
  kind: BlockKind;
  /** What the part calls it for its pages. */
  name?: string;
  /** What the part says. */
  shared: string;
  /** The words are formatted text. */
  rich: boolean;
}

const KEYS: readonly OwnKey[] = ['href', 'src', 'alt'];

/**
 * The words, links and pictures of a part, from top to bottom, and which blocks a page may leave out.
 * What shows a field of a post is left out, and so is what the part keeps the same on every page. Of a
 * block that `own` leaves out only the way back is there.
 */
export function ownFields(blocks: Node[], own: OwnWords = {}): OwnField[] {
  return blocks.flatMap((node) => {
    const known = blockOf(node.kind);
    if (!known || node.kind === 'page' || node.kind === 'part') return ownFields(node.children, own);
    const { id, kind } = node;
    const { shared: rules = {}, ...props } = node.props as Record<string, unknown> & { shared?: { name?: string; fixed?: true; hideable?: true } };
    const base = { id, kind: kind as BlockKind, ...(rules.name && { name: rules.name }) };
    const leave: OwnField[] = rules.hideable ? [{ ...base, key: 'hidden', shared: '', rich: false }] : [];
    if (leave.length && own[id]?.hidden) return leave;
    const field = (key: OwnKey, prop: string): OwnField[] =>
      Object.hasOwn(known.props, prop) ? [{ ...base, key, shared: String(props[prop] ?? ''), rich: key === 'text' && props.rich === true }] : [];
    const words = node.binding || rules.fixed ? [] : [...(known.text ? field('text', known.text) : []), ...KEYS.flatMap((key) => field(key, key))];
    return [...leave, ...words, ...ownFields(node.children, own)];
  });
}

/** `own` with one value more, or without it when it is empty: the page follows the part again. */
export function withOwn(own: OwnWords, { id, key }: Pick<OwnField, 'id' | 'key'>, value: string | true): OwnWords {
  const { [key]: _, ...rest } = own[id] ?? {};
  const next = value ? { ...rest, [key]: value } : rest;
  const { [id]: __, ...others } = own;
  return Object.keys(next).length ? { ...others, [id]: next } : others;
}
