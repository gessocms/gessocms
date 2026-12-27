import type { Values } from '../blocks/addons';

export type NodeId = string;

/** CSS properties a block may set. Each is one undoable `set_style`/`unset_style`. */
export type StyleName = keyof typeof import('../../../crates/gesso-core/src/styles.json');

/** When a style applies that is not there all the time: `grammar.json` in gesso-core. */
export type StateName = 'open' | 'visited' | 'current' | 'parent-hover' | 'hover' | 'focus' | 'active' | 'enter';

/** A bare name applies at every width. What stands before it says when it applies: at 768px (tablet) or 480px (mobile) and below, in dark mode, or in a state. */
export type StyleKey = `${'' | 'tablet:' | 'mobile:'}${'' | 'dark:'}${'' | `${StateName}:`}${StyleName}`;

/** Parts of a node that take a value of their own from an item. */
export type BoundProp = 'href' | 'src' | 'alt' | 'label' | 'datetime' | 'shown';
export type FilterOp = 'eq' | 'ne' | 'contains' | 'gt' | 'gte' | 'lt' | 'lte' | 'empty' | 'not_empty';
export interface SortKey {
  field: string;
  dir?: 'asc' | 'desc';
}
export interface Filter {
  field: string;
  op: FilterOp;
  /** Text, a number, true or false, or `$current` for the item an item template shows. */
  value?: string | number | boolean;
}

/** Which items a list shows. */
export interface ListSettings {
  /** Nothing here: the order set for the collection. */
  sort?: SortKey[];
  /** An item has to match all of them. */
  filter?: Filter[];
  limit?: number;
  offset?: number;
  /** Spreads the list over pages of this many items. */
  per_page?: number;
  /** On the page of an item, the items next to it in this order. */
  near?: boolean;
  /** Shown when nothing matches. */
  empty?: string;
  /** Without such a text, visitors do not see the section around a list with nothing in it. */
  hide_empty?: boolean;
}

/**
 * What a node shows from a collection. A field is named by its key, `$title` and the like name what
 * every item has, and `author.name` a field of the item that a reference points at.
 */
export interface Binding {
  collection: string;
  /** Shown as the node's text or image. On a list, the field with several values it repeats. */
  field?: string;
  /** The older name of `props.href`. */
  href?: string;
  props?: { [P in BoundProp]?: string };
  list?: ListSettings;
}

/** How a block of a shared part differs in one of its looks. `null` takes away what it has in the usual one. */
export interface InLook {
  style?: { [K in StyleKey]?: string | null };
  look?: string | null;
  classes?: string | null;
  variant?: string | null;
  hidden?: true;
}
/** What a block of a shared part leaves to the pages it stands on. */
export interface Shared {
  /** What the pages call it. */
  name?: string;
  /** Pages show it as it is. */
  fixed?: true;
  /** A page may leave it out. */
  hideable?: true;
  /** By the id of the look. */
  looks?: Record<string, InLook>;
}
/** A look of a shared part beside the usual one. */
export interface Variant {
  id: string;
  name: string;
}

interface NodeBase<K extends string, P> {
  id: NodeId;
  kind: K;
  /** Every block can wear block styles of the site: their ids, with a space between them. A page can hold a shared part with its looks. */
  props: P & { classes?: string } & (K extends 'page' ? { variants?: Variant[] } : { shared?: Shared });
  style?: { [K in StyleKey]?: string };
  content?: string;
  binding?: Binding;
  children: Node[];
}

type Len = number | string;
/** How a bound date or number is written. */
export type Format = 'date:iso' | 'date:long' | 'date:medium' | 'number:0' | 'number:2';

/** What a page says differently in a shared part, by the id a block has in the part. */
export type OwnWords = Record<string, { text?: string; href?: string; src?: string; alt?: string; hidden?: true }>;

/** Every block of the registry, with its properties. `blocks/registry.test.ts` compares the two. */
export type Node =
  | NodeBase<'page', {}>
  | NodeBase<'section', { padding?: Len; anchor?: string; repeats?: string }>
  | NodeBase<'container', { padding?: Len; gap?: Len; anchor?: string; repeats?: string }>
  | NodeBase<'heading', { text: string; level: 1 | 2 | 3 | 4 | 5 | 6; rich?: boolean; format?: Format; look?: string; optional?: boolean }>
  | NodeBase<'text', { text: string; rich?: boolean; format?: Format; look?: string; optional?: boolean }>
  | NodeBase<'image', { src?: string; alt?: string; decorative?: boolean; optional?: boolean }>
  | NodeBase<'button', { label: string; href?: string; format?: Format; look?: string; optional?: boolean }>
  | NodeBase<'link', { href?: string; text?: string; format?: Format; look?: string; optional?: boolean }>
  | NodeBase<'embed', { href?: string; text?: string; ask?: boolean; shows?: 'map' | 'film' | 'booking' }>
  | NodeBase<'video', { src?: string; poster?: string; text?: string }>
  | NodeBase<'icon', { icon: string; text?: string; href?: string; optional?: boolean }>
  | NodeBase<'divider', {}>
  | NodeBase<'accordion', { text: string; open?: boolean; look?: string; optional?: boolean }>
  | NodeBase<'form', { form?: string }>
  | NodeBase<'logo', { src?: string; look?: string }>
  | NodeBase<'menu', { stacked?: boolean }>
  | NodeBase<'modes', {}>
  | NodeBase<'languages', {}>
  | NodeBase<'columns', { anchor?: string; repeats?: string }>
  | NodeBase<'button-group', { anchor?: string; repeats?: string }>
  | NodeBase<'gallery', { anchor?: string; repeats?: string }>
  | NodeBase<'social-links', { anchor?: string; repeats?: string }>
  | NodeBase<'list', { marks?: 'points' | 'numbers' | 'ticks' | 'none'; anchor?: string; repeats?: string }>
  | NodeBase<'quote', { anchor?: string }>
  | NodeBase<'table', { text?: string; head?: boolean; side?: boolean; anchor?: string; repeats?: string }>
  | NodeBase<'tabs', { anchor?: string; repeats?: string }>
  | NodeBase<'code', { text?: string }>
  | NodeBase<'audio', { src?: string; text?: string }>
  | NodeBase<'spacer', {}>
  | NodeBase<'breadcrumbs', {}>
  | NodeBase<'contents', { depth?: number; here?: boolean }>
  | NodeBase<'search', {}>
  | NodeBase<'collection-list', {}>
  | NodeBase<'addon', { block: string; fields?: Values; options?: Record<string, boolean | string | number>; anchor?: string }>
  | NodeBase<'part', { part: string; variant?: string; own?: OwnWords }>;

/** The words, links and pictures given to a ready-made section, by their name in its catalogue. */
export type SectionTexts = Record<string, string | Record<string, string>[]>;

export type Patch = Op[];

type PropsOf<K extends Node['kind']> = Extract<Node, { kind: K }>['props'];

type SetOp = {
  [K in Node['kind']]: {
    [P in keyof PropsOf<K> & string]: { op: 'set'; id: NodeId; prop: P; value: PropsOf<K>[P] };
  }[keyof PropsOf<K> & string];
}[Node['kind']];

export type Op =
  | {
      op: 'insert';
      parent: NodeId;
      index: number;
      node: Node;
      /** The ready-made section that `node` was built from. It is saved by this name. */
      section?: { name: string; texts: SectionTexts };
    }
  | { op: 'remove'; id: NodeId }
  | { op: 'move'; id: NodeId; parent: NodeId; index: number }
  | SetOp
  | { op: 'unset'; id: NodeId; prop: string }
  | { op: 'set_style'; id: NodeId; prop: StyleKey; value: string }
  | { op: 'unset_style'; id: NodeId; prop: StyleKey }
  | { op: 'set_content'; id: NodeId; content: string | null }
  | { op: 'set_binding'; id: NodeId; binding: Binding | null };

/** What visitors see of a page or an item, and what waits. The server decides it. */
export interface Standing {
  public: boolean;
  pending: 'none' | 'changes' | 'planned';
  goesLiveAt: string | null;
  /** What goes live then is the text that was planned, and the draft says something else by now. */
  olderPlan?: true;
  review: 'in_review' | 'changes_requested' | 'approved' | null;
  /** The agent whose draft nobody has read yet. */
  unreadBy: string | null;
  /** When it goes offline by itself. */
  endsAt?: string;
  /** The release it goes online with. */
  releaseId?: string;
}

export interface Page {
  id: string;
  name: string;
  /** Null for an item template and a shared part, which have no address of their own. */
  slug?: string | null;
  kind?: 'page' | 'item_template' | 'part';
  /** The collection an item template lays out. */
  collectionId?: string | null;
  root: Node;
  siteId?: string;
  /** The language it is in, on a site with several. */
  lang?: string;
  standing?: Standing;
  /** Draft revision on the server that `root` was read from. */
  revision?: number;
}
