/**
 * The blocks a page is made of. The list is crates/gesso-core/src/blocks.json, which the server
 * checks edits with, so a block is described once.
 */
import blocks from 'virtual:blocks';
import type { Node } from '../state/types';

export type PropType =
  | 'text'
  | 'url'
  | 'picture'
  | 'flag'
  | 'choice'
  | 'number'
  | 'level'
  | 'length'
  | 'anchor'
  | 'format'
  | 'look'
  | 'word'
  | 'part'
  | 'own';

export interface Prop {
  type: PropType;
  required?: boolean;
  options?: string[];
  min?: number;
  max?: number;
}

export interface Block {
  name: string;
  /** Holds other blocks. */
  box?: boolean;
  /** The property with its words. */
  text?: string;
  /** Which styles of the site it can wear. */
  looks?: 'text' | 'button';
  /** Looks different while it is pointed at or focused. */
  states?: boolean;
  /** A bare one may be added without the permission to change the design. */
  plain?: boolean;
  props: Record<string, Prop>;
  start?: { props?: Record<string, unknown>; style?: Record<string, string> };
}

export type BlockKind = Exclude<Node['kind'], 'page'>;

/** In the order they are offered: what is written most often first. */
export const BLOCK_KINDS = Object.keys(blocks) as BlockKind[];

/** Those of the menus. A shared part is chosen by its own name. */
export const OFFERED = BLOCK_KINDS.filter((kind) => kind !== 'part');

export function blockOf(kind: string): Block | undefined {
  return Object.hasOwn(blocks, kind) ? blocks[kind] : undefined;
}

export function isBlockKind(kind: string): kind is BlockKind {
  return Object.hasOwn(blocks, kind);
}

/** What people call it, as at the start of a sentence. */
export function blockName(kind: string): string {
  return blockOf(kind)?.name ?? kind;
}
