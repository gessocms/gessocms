/** One collection in the file that `gesso types` writes. */
export interface Kind {
  /** Its values by the keys of the fields. */
  data: object;
  /** Fields that lead to something else: the slug of a collection, `image` or `file`. */
  links: object;
}

/** Without that file every collection is known, and nothing about its fields. */
export type AnyContent = Record<string, { data: Record<string, any>; links: Record<string, string> }>;

export type Slug<C> = keyof C & string;
type Data<C, S extends Slug<C>> = C[S] extends { data: infer D } ? D : never;
type Links<C, S extends Slug<C>> = C[S] extends { links: infer L } ? L : never;
type Linked<C, S extends Slug<C>> = keyof Links<C, S> & string;

/** `author`, or `author.photo` for what the author leads to. */
export type Expand<C, S extends Slug<C>> = Linked<C, S> | `${Linked<C, S>}.${string}`;
type First<E extends string> = E extends `${infer K}.${string}` ? K : E;

type Target<C, T> = T extends 'image' ? Image : T extends 'file' ? FileOf : T extends Slug<C> ? Item<C, T> : unknown;
/** What is not public is `null`, and left out of a list. */
type Followed<C, Value, T> = NonNullable<Value> extends readonly unknown[] ? Target<C, T>[] : Target<C, T> | null;

/** The values of an item, with whole things where `expand` named the field. */
export type Expanded<C, S extends Slug<C>, E extends string> = {
  [K in keyof Data<C, S>]: K extends First<E> ? (K extends keyof Links<C, S> ? Followed<C, Data<C, S>[K], Links<C, S>[K]> : Data<C, S>[K]) : Data<C, S>[K];
};

/** A published item. Times are in milliseconds since 1970. */
export interface Item<C, S extends Slug<C>, E extends string = never> {
  id: string;
  slug: string;
  /** `null` when items of the collection have no page. */
  url: string | null;
  publishedAt: number;
  updatedAt: number;
  data: Expanded<C, S, E>;
}

export interface Image {
  id: string;
  url: string;
  type: string;
  alt: string;
  width: number;
  height: number;
  sizes: { url: string; width: number; height: number }[];
}

export interface FileOf {
  id: string;
  url: string;
  type: string;
  name: string;
  bytes: number;
}

export interface PageLine {
  /** Without the outer slashes. Empty for the home page. */
  slug: string;
  url: string;
  title: string;
  publishedAt: number;
}

export interface Page extends PageLine {
  seo: Record<string, unknown>;
  tree: Block;
}

export interface Block {
  id: string;
  kind: string;
  children?: Block[];
  [setting: string]: unknown;
}

/** A part of a list. */
export interface Part<T> {
  data: T[];
  page: { limit: number; nextCursor: string | null; total?: number };
}

type Op = 'eq' | 'ne' | 'contains' | 'lt' | 'lte' | 'gt' | 'gte' | 'empty' | 'not_empty';
type Plain = string | number | boolean;

export interface ListOptions {
  /** 1 to 100. */
  limit?: number;
  cursor?: string;
}

export interface ItemOptions<C, S extends Slug<C>> extends ListOptions {
  /** A field, or `publishedAt`, `updatedAt` and `slug`, with `-` in front for the other way round. */
  sort?: string;
  /** `{ price: { gte: 10 }, color: 'red' }`. All have to match. */
  filter?: { [K in (keyof Data<C, S> & string) | 'slug' | 'publishedAt' | 'updatedAt' | 'createdAt']?: Asks };
}

type Asks = Plain | { [O in Op]?: Plain };

/** Filters by the fields of an item, and by those of the items it refers to: `'author.name'`. */
export type Match<C, S extends Slug<C>> = { [K in (keyof Data<C, S> & string) | 'publishedAt' | 'updatedAt' | `${Linked<C, S>}.${string}`]?: Asks };

export interface LiveOptions<C, S extends Slug<C>> extends Omit<ItemOptions<C, S>, 'filter'> {
  /** `{ price: { gte: 10 }, 'author.name': 'Ida' }`. All have to match. */
  filter?: Match<C, S>;
  /** One of these has to match as well, with all that is in it. */
  anyOf?: readonly Match<C, S>[];
}

/** Where something is, and what people do with it. */
interface Standing {
  /** When it goes online by itself. */
  scheduledFor: string | null;
  review: string | null;
  /** Goes up with every change. Send it with a write, and nothing newer is overwritten. */
  revision: number;
}

export interface Draft<C, S extends Slug<C>> extends Standing {
  id: string;
  slug: string;
  title: string;
  state: 'draft' | 'published' | 'changed' | 'trashed';
  publishedAt: number | null;
  createdAt: number;
  updatedAt: number;
  position: number;
  /** A draft can lack what is required. */
  data: Partial<Data<C, S>>;
  seo: Seo;
  /** What keeps it from being published. Not in lists. */
  problems?: { field: string; message: string; code?: string }[];
}

export interface Seo {
  title?: string;
  description?: string;
  canonical?: string;
  socialTitle?: string;
  socialDescription?: string;
  socialImage?: string;
  noindex?: boolean;
}

export interface ItemChange<C, S extends Slug<C>> {
  slug?: string;
  /** What is missing stays, and `null` empties a field. */
  data?: { [K in keyof Data<C, S>]?: Data<C, S>[K] | null };
  seo?: { [K in keyof Seo]?: Seo[K] | null };
}

export interface DraftLine extends Standing {
  id: string;
  slug: string;
  title: string;
  state: 'draft' | 'published' | 'changed';
  updatedAt: number;
}

export interface DraftPage extends DraftLine {
  publishedAt: number | null;
  seo: Required<Seo> & { redirects: string[] };
  content: PageBlock;
}

export interface PageBlock {
  /** Without one the block is new. */
  id?: string;
  kind: string;
  content?: string | null;
  props?: Record<string, unknown>;
  style?: Record<string, unknown>;
  children?: PageBlock[];
  [more: string]: unknown;
}

/** One of these at a time. */
export type PageChange =
  | { title?: string; slug?: string }
  | { seo: { [K in keyof Seo]?: Seo[K] | null } & { redirects?: string[] } }
  | { changes: { op: string; [key: string]: unknown }[] }
  | { content: PageBlock };

export interface Checks {
  atOnce: boolean;
  seen: string;
  url: string | null;
  live: string | null;
  findings: { level: 'stop' | 'warn' | 'note'; code: string; title: string; message: string; known: boolean; fields?: string[]; nodes?: string[]; links?: string[] }[];
}

export interface Went extends Omit<DraftLine, 'updatedAt'> {
  publishedAt: number | null;
  url: string | null;
  site: string | null;
  siteError: string | null;
}

export interface Version {
  id: string;
  name: string;
  kind: string;
  author: string | null;
  createdAt: number | string;
}

export interface Field {
  id: string;
  key: string;
  name: string;
  type: string;
  required: boolean;
  position: number;
  help: string;
  options: Record<string, unknown>;
}

export interface Collection {
  id: string;
  name: string;
  slug: string;
  singularName: string;
  description: string;
  route: string | null;
  titleField: string | null;
  settings: Record<string, unknown>;
  fields: Field[];
  items: number;
  live: number;
}

export type NewCollection = Pick<Collection, 'name'> & Partial<Pick<Collection, 'slug' | 'singularName' | 'description' | 'route'>> & { pages?: boolean };
export type CollectionChange = Partial<Pick<Collection, 'name' | 'slug' | 'singularName' | 'description' | 'route' | 'titleField' | 'settings'>>;
export type NewField = Pick<Field, 'name'> & Partial<Omit<Field, 'id' | 'name'>>;
export type FieldChange = Partial<Omit<Field, 'id'>> & { acceptLoss?: boolean };

export interface LibraryFile {
  id: string;
  /** Its whole address. */
  url: string;
  src: string;
  name: string;
  alt: string;
  kind: string;
  mime: string;
  bytes: number;
  width: number | null;
  height: number | null;
  [more: string]: unknown;
}

export interface Me {
  key: string;
  person: string;
  scopes: string[];
  collections: string[] | null;
  site: { id: string; name: string; url: string | null };
  version: string;
}

export interface Form {
  id: string;
  title: string;
  active: boolean;
  fields: Record<string, unknown>[];
}

export interface Message {
  id: number | string;
  createdAt: string | number;
  answers: string[];
}

export interface MenuLink {
  label: string;
  href: string;
  /** 1 for a link below the one before it. */
  depth?: number;
}

export interface Menu {
  links: MenuLink[];
  revision: number;
}

export interface Redirect {
  id: string;
  from: string;
  to: string | null;
  target: { type: 'page' | 'item'; id: string } | null;
  createdAt: string | number;
}

export interface Manifest {
  format: number;
  version: string;
  site: string;
  things: { kind: 'page' | 'part' | 'layout' | 'form'; id: string; title: string; slug?: string; draft: string; live?: string; revision: number }[];
  [more: string]: unknown;
}

export interface Promoted {
  /** `null` after a check. */
  id: string | null;
  release: { id: string; name: string; state: string; review: string } | null;
  changed: { id: string; kind: string; title: string; made: boolean }[];
  /** Give it to `publish`, so that nothing goes online that changed since. */
  seen: { id: string; seen: string }[];
  waitForApproval: number;
}

/** A draft, in the shape that it would have if it was published now. */
export type Preview = {
  /** Where it would be on the site. */
  path: string | null;
  expiresAt: number;
} & ({ type: 'page'; page: Page } | { type: 'item'; collection: string; item: Item<AnyContent, string> });
