/** Collections, their fields and their items, as the server describes them. */
import type { MediaItem } from '../media/api';

export type FieldType =
  | 'text' | 'longtext' | 'richtext' | 'number' | 'date' | 'datetime' | 'bool' | 'select' | 'image' | 'gallery'
  | 'file' | 'url' | 'email' | 'color' | 'ref' | 'multiref' | 'repeater' | 'json';

export type Value = string | number | boolean | null | Value[] | { [key: string]: Value };
export type Data = Record<string, Value>;

export interface FieldChoice {
  value: string;
  label?: string;
}

export interface FieldOptions {
  default?: Value;
  placeholder?: string;
  min?: number;
  max?: number;
  pattern?: string;
  unique?: boolean;
  options?: FieldChoice[];
  multiple?: boolean;
  /** Slug of the collection a reference points into. */
  collection?: string;
  /** Fields of every row of a repeater. */
  fields?: SubField[];
}

export interface SubField {
  key: string;
  name: string;
  type: FieldType;
  required?: boolean;
  help?: string;
  options?: FieldOptions;
}

export interface Field extends SubField {
  id: string;
  required: boolean;
  help: string;
  options: FieldOptions;
  position: number;
}

export interface SortKey {
  field: string;
  dir: 'asc' | 'desc';
}

export interface Settings {
  sort?: SortKey[];
  feed: boolean;
  feed_full: boolean;
  seo: { title?: string | null; description?: string | null; image?: string | null };
  public_api: boolean;
}

export interface Collection {
  id: string;
  site_id: string;
  name: string;
  slug: string;
  singular_name: string;
  description: string;
  /** Path in front of every item. Without one, items have no pages. */
  route: string | null;
  template_page_id: string | null;
  title_field: string | null;
  settings: Settings;
  /** Items outside the trash, and those that are live. */
  items: number;
  live: number;
  fields: Field[];
}

export type State = 'draft' | 'published' | 'changed' | 'trashed';
export type Review = 'in_review' | 'changes_requested' | 'approved';

/** An item that a reference points at, or that a search found. */
export interface Choice {
  id: string;
  collection_id: string;
  title: string;
  slug: string;
  state: State;
}

export interface Problem {
  field: string;
  code: string;
  message: string;
}

export interface Row {
  id: string;
  slug: string;
  title: string;
  state: State;
  status: 'draft' | 'published';
  revision: number;
  position: number;
  created_at: number;
  author: string | null;
  updated_at: number;
  published_at: number | null;
  first_published_at: number | null;
  scheduled_for: string | null;
  review: Review | null;
  data: Data;
}

export interface Content {
  slug: string;
  data: Data;
  seo: Data;
}

export interface ItemDoc extends Content {
  id: string;
  collection_id: string;
  site_id: string;
  title: string;
  state: State;
  status: 'draft' | 'published';
  revision: number;
  created_at: number;
  created_by: string | null;
  updated_at: number;
  live: (Content & { published_at: number; first_published_at: number }) | null;
  path: string | null;
  problems: Problem[];
  refs: Choice[];
  media: MediaItem[];
}

export interface Kit {
  id: string;
  name: string;
  singular_name: string;
  description: string;
  route: string;
  title_field: string;
  fields: SubField[];
}

export const STATES: Record<State, string> = {
  draft: 'Draft',
  published: 'Published',
  changed: 'Unpublished changes',
  trashed: 'In the trash',
};

export const REVIEWS: Record<Review, string> = {
  in_review: 'In review',
  changes_requested: 'Changes requested',
  approved: 'Approved',
};

/** What people choose from when they add a field, in this order. */
export const TYPES: { type: FieldType; name: string; hint: string; icon: string }[] = [
  { type: 'text', name: 'Short text', hint: 'A title, a name, one line', icon: 'M5 7V5h14v2 M12 5v14 M9 19h6' },
  { type: 'longtext', name: 'Long text', hint: 'A few sentences without formatting', icon: 'M4 6h16 M4 10h16 M4 14h16 M4 18h9' },
  { type: 'richtext', name: 'Article text', hint: 'Headings, links, images and more', icon: 'M4 5h10 M9 5v14 M7 19h4 M16 12h5 M16 16h5 M16 20h5' },
  { type: 'image', name: 'Image', hint: 'One picture from the media library', icon: 'M4 5h16v14H4z M4 16l5-5 4 4 3-3 4 4 M15 9h.01' },
  { type: 'gallery', name: 'Gallery', hint: 'Several pictures in order', icon: 'M7 7h13v13H7z M4 16V4h12 M7 17l4-4 3 3 2-2 4 4' },
  { type: 'date', name: 'Date', hint: 'A day', icon: 'M4 6h16v14H4z M4 10h16 M8 3v5 M16 3v5' },
  { type: 'datetime', name: 'Date and time', hint: 'A moment, with its time zone', icon: 'M12 4a8 8 0 1 0 0 16 8 8 0 0 0 0-16z M12 8v4l3 2' },
  { type: 'number', name: 'Number', hint: 'A price, a year, an amount', icon: 'M9 4L7 20 M17 4l-2 16 M4 9h16 M4 15h16' },
  { type: 'bool', name: 'Yes or no', hint: 'A switch', icon: 'M8 7h8a5 5 0 0 1 0 10H8A5 5 0 0 1 8 7z M8 10a2 2 0 1 0 0 4 2 2 0 0 0 0-4z' },
  { type: 'select', name: 'Choice', hint: 'One or more from a fixed list', icon: 'M4 6h16v12H4z M9 11l3 3 3-3' },
  { type: 'ref', name: 'Reference', hint: 'One item of a collection, such as an author', icon: 'M10 14a4 4 0 0 0 6 0l3-3a4 4 0 0 0-6-6l-1 1 M14 10a4 4 0 0 0-6 0l-3 3a4 4 0 0 0 6 6l1-1' },
  { type: 'multiref', name: 'References', hint: 'Several items, such as tags', icon: 'M4 7h9 M4 12h9 M4 17h9 M17 5v14 M14 8l3-3 3 3 M14 16l3 3 3-3' },
  { type: 'url', name: 'Link', hint: 'An address on the web', icon: 'M7 17L17 7 M9 7h8v8 M5 5v14h14' },
  { type: 'email', name: 'Email address', hint: 'name@example.com', icon: 'M3 6h18v12H3z M3 7l9 7 9-7' },
  { type: 'color', name: 'Color', hint: 'A color value', icon: 'M12 3s7 7 7 12a7 7 0 0 1-14 0c0-5 7-12 7-12z' },
  { type: 'file', name: 'File', hint: 'One file from the media library', icon: 'M6 3h8l4 4v14H6z M14 3v5h4' },
  { type: 'repeater', name: 'Repeating rows', hint: 'A list whose rows have fields of their own', icon: 'M4 4h16v6H4z M4 14h16v6H4z M8 7h5 M8 17h5' },
  { type: 'json', name: 'Data', hint: 'JSON for developers', icon: 'M9 4c-3 0-1 7-4 8 3 1 1 8 4 8 M15 4c3 0 1 7 4 8-3 1-1 8-4 8' },
];

export const typeOf = (type: FieldType) => TYPES.find((t) => t.type === type) ?? TYPES[0];

/** What a field can become without losing its values as a rule. The server decides about each of them. */
export const CONVERSIONS: Partial<Record<FieldType, FieldType[]>> = {
  text: ['longtext', 'richtext', 'number', 'date', 'datetime', 'select', 'url', 'email', 'color'],
  longtext: ['text', 'richtext'],
  richtext: ['longtext', 'text'],
  number: ['text'],
  date: ['datetime', 'text'],
  datetime: ['date', 'text'],
  bool: ['text'],
  select: ['text'],
  image: ['gallery', 'file'],
  gallery: ['image'],
  url: ['text'],
  email: ['text'],
  color: ['text'],
  ref: ['multiref'],
  multiref: ['ref'],
  repeater: ['json'],
};

/** Fields that need the width of the writing column. */
export const isWide = (type: FieldType) => type === 'richtext' || type === 'repeater';

/** What one item is called in a sentence: "post", "team member". */
export function singular(collection: Pick<Collection, 'name' | 'singular_name'>): string {
  return collection.singular_name.trim() || 'Item';
}
export const lower = (name: string) => (/^\p{Lu}\p{Lu}/u.test(name) ? name : name.charAt(0).toLowerCase() + name.slice(1));

/** What several of them are called. Not every name can be counted: "3 posts", but not "3 archive". */
export const plural = ({ name }: Pick<Collection, 'name'>) => (/s$/i.test(name.trim()) ? lower(name.trim()) : 'items');
export const countText = (n: number, collection: Pick<Collection, 'name' | 'singular_name'>) =>
  `${n.toLocaleString()} ${n === 1 ? lower(singular(collection)) : plural(collection)}`;

/** The field that names an item, as the server chooses it. */
export function titleField(collection: Pick<Collection, 'title_field' | 'fields'>): Field | undefined {
  return collection.fields.find((f) => f.key === collection.title_field);
}

export const isEmpty = (value: Value | undefined) =>
  value === undefined || value === null || value === '' || (Array.isArray(value) && !value.length);

export const same = (a: unknown, b: unknown) => a === b || JSON.stringify(a ?? null) === JSON.stringify(b ?? null);

const WORD_BREAKS = /<\/(?:p|h\d|li|blockquote|tr|pre|figcaption|div)>|<br\s*\/?>/gi;
/** The words of formatted text, to show or compare them. */
export function wordsOf(html: string): string {
  return html
    .replace(WORD_BREAKS, '\n')
    .replace(/<[^>]+>/g, '')
    .replace(/&nbsp;/g, ' ')
    .replace(/&lt;/g, '<')
    .replace(/&gt;/g, '>')
    .replace(/&quot;/g, '"')
    .replace(/&#39;/g, "'")
    .replace(/&amp;/g, '&')
    .replace(/[^\S\n]+/g, ' ')
    .replace(/\n{2,}/g, '\n')
    .trim();
}

const dayFormat = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeZone: 'UTC' });
const timeFormat = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'short' });
const recentFormat = new Intl.DateTimeFormat(undefined, { month: 'short', day: 'numeric' });
const oldFormat = new Intl.DateTimeFormat(undefined, { year: 'numeric', month: 'short', day: 'numeric' });

/** `2026-12-22` as people write it here. A day has no time zone. */
export function dayText(day: string): string {
  const time = Date.parse(day + 'T00:00:00Z');
  return Number.isNaN(time) ? day : dayFormat.format(time);
}
export const momentText = (at: string | number) => {
  const time = typeof at === 'number' ? at : Date.parse(at);
  return Number.isNaN(time) ? String(at) : timeFormat.format(time);
};

/** Short enough for a column: minutes and hours today, then the date. */
export function sinceText(at: number, now = Date.now()): string {
  const minutes = Math.floor((now - at) / 60_000);
  if (minutes < 1) return 'just now';
  if (minutes < 60) return `${minutes} min ago`;
  if (minutes < 1440) return `${Math.floor(minutes / 60)} hr ago`;
  return (new Date(at).getFullYear() === new Date(now).getFullYear() ? recentFormat : oldFormat).format(at);
}

/** Names for what a value points at. */
export interface Names {
  refs: ReadonlyMap<string, Choice>;
  media: ReadonlyMap<string, MediaItem>;
}
export const NO_NAMES: Names = { refs: new Map(), media: new Map() };

export function choiceLabel(field: SubField, value: Value): string {
  return field.options?.options?.find((o) => o.value === value)?.label || String(value);
}

/** A value in words, for tables and comparisons. Empty when there is none. */
export function valueText(field: SubField, value: Value | undefined, names: Names = NO_NAMES): string {
  if (isEmpty(value)) return '';
  const each = (one: (v: Value) => string) => (Array.isArray(value) ? value : [value as Value]).map(one).join(', ');
  switch (field.type) {
    case 'bool':
      return value ? 'Yes' : 'No';
    case 'number':
      return typeof value === 'number' ? value.toLocaleString(undefined, { maximumFractionDigits: 10, useGrouping: false }) : String(value);
    case 'date':
      return dayText(String(value));
    case 'datetime':
      return momentText(String(value));
    case 'richtext':
      return wordsOf(String(value));
    case 'select':
      return each((v) => choiceLabel(field, v));
    case 'ref':
    case 'multiref':
      return each((v) => names.refs.get(String(v))?.title ?? 'Missing item');
    case 'image':
    case 'file':
    case 'gallery':
      return each((v) => names.media.get(String(v))?.name ?? 'Missing file');
    case 'repeater':
      return Array.isArray(value) ? value.map((row) => rowText(field, row, names)).join('\n') : '';
    case 'json':
      return JSON.stringify(value);
    default:
      return String(value);
  }
}

/** One row of a repeater in a line. */
export function rowText(field: SubField, row: Value, names: Names = NO_NAMES): string {
  if (typeof row !== 'object' || row === null || Array.isArray(row)) return '';
  return (field.options?.fields ?? [])
    .map((sub) => valueText(sub, row[sub.key], names))
    .filter(Boolean)
    .join(' · ');
}

/** A key from a name, as the server would make it. */
export function fieldKey(name: string): string {
  const plain = name.normalize('NFKD').replace(/[\p{M}'’]/gu, '').toLowerCase();
  return plain
    .replace(/[^a-z0-9]+/g, '_')
    .replace(/^[_0-9]+/, '')
    .slice(0, 64)
    .replace(/_+$/, '');
}

/** The values a new item starts with. The server fills in the same ones. */
export function startValues(fields: readonly SubField[], now = new Date()): Data {
  const data: Data = {};
  for (const { key, type, options } of fields) {
    const value = options?.default;
    if (value === undefined || value === null) continue;
    data[key] = value !== '$now' ? value
      : type === 'date' ? now.toISOString().slice(0, 10)
      : type === 'datetime' ? now.toISOString().slice(0, 19) + 'Z'
      : value;
  }
  return data;
}

export const itemUrl = (id: string) => '?item=' + encodeURIComponent(id);
/** A page that lays out items opens with the tools for layouts. */
export const designUrl = (page: string) => '?page=' + encodeURIComponent(page) + '#design';
export const collectionUrl = (id: string, show?: 'fields' | 'settings') =>
  '?collection=' + encodeURIComponent(id) + (show ? '&show=' + show : '');
