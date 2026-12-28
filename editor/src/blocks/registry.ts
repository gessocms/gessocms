/**
 * The blocks a page is made of. The list is crates/gesso-core/src/blocks.json, which the server
 * checks edits with, so a block is described once.
 */
import { blocks, props } from 'virtual:blocks';
import type { Node } from '../state/types';
import { t } from '../words';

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
  | 'icon'
  | 'form'
  | 'part'
  | 'own'
  | 'variant'
  | 'variants'
  | 'shared'
  | 'addon'
  | 'fields'
  | 'options';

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
  /** Opens and closes. */
  opens?: boolean;
  /** A bare one may be added without the permission to change the design. */
  plain?: boolean;
  /** The server writes its HTML, also for the canvas. */
  drawn?: boolean;
  /** What it is called by what it shows. */
  called?: Record<string, string>;
  props: Record<string, Prop>;
}

export type BlockKind = Exclude<Node['kind'], 'page'>;

const BLOCKS = new Map(
  Object.entries(blocks).map(([kind, block]): [string, Block] => [
    kind,
    {
      ...block,
      props: Object.fromEntries(
        block.props.split(' ').filter(Boolean).map((name) => {
          const key = name.replace('!', '');
          return [key, { ...props[key], required: key !== name }];
        }),
      ),
    },
  ]),
);

/** In the order they are offered: what is written most often first. */
export const BLOCK_KINDS = [...BLOCKS.keys()] as BlockKind[];

export const blockOf = (kind: string): Block | undefined => BLOCKS.get(kind);

export function isBlockKind(kind: string): kind is BlockKind {
  return BLOCKS.has(kind);
}

/** What people call it, as at the start of a sentence. */
export function blockName(kind: string): string {
  return blockOf(kind)?.name ?? kind;
}

/** The name of what a block shows, where one kind shows several things: a map, a film, a newsletter from another service, or what an add-on brings. */
export function shownName({ kind, props }: Pick<Node, 'kind' | 'props'>): string | undefined {
  const { shows, block, href, text } = props as Record<string, string | undefined>;
  // What an owner let in. It has the name that the owner gave it.
  if (kind === 'embed' && href?.startsWith('code:')) return text || t('blocks.addons.from_another_service');
  return blockOf(kind)?.called?.[shows ?? block!];
}
