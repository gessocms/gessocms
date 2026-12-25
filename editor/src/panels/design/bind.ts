import { listsAround, type Bound, type Rows, type Shown, type Values } from '../../canvas/bound';
import { sourceName } from '../../canvas/names';
import { clipUtf8 } from '../../layers/basics';
import type { Binding, BoundProp, Format, Node, Op, Page } from '../../state';
import type { Collection, Field } from './collections';
import { t } from '../../words';

/** A part of a block that can show a field. */
export type Part = 'text' | 'image' | 'href' | 'alt';

export const PART_NAMES: Record<Part, string> = { text: t('panels.design.bind.text'), image: t('panels.design.bind.image'), href: t('panels.design.bind.address'), alt: t('panels.design.bind.image_description') };

/** An item that the blocks at some place can read. */
export interface Scope {
  collection: Collection;
  /** The repeated field, when the list goes through the values of one. */
  row?: Field;
  listed: boolean;
}
export interface Source {
  source: string;
  name: string;
  type: string;
}
export interface SourceGroup {
  name: string;
  sources: Source[];
}

/** What every item has. `$slug` is left out: an address is more useful. */
const SYSTEM: Record<string, [name: string, type: string]> = {
  $title: [t('panels.design.bind.title'), 'text'],
  $url: [t('panels.design.bind.address_of_its_page'), 'address'],
  $author: [t('panels.design.bind.written_by'), 'text'],
  $published_at: [t('panels.design.bind.date_published'), 'datetime'],
  $updated_at: [t('panels.design.bind.date_changed'), 'datetime'],
  $index: [t('panels.design.bind.number_in_the_list'), 'number'],
  $slug: [t('panels.design.bind.last_part_of_the_address'), 'text'],
};
const WORDS = ['text', 'longtext', 'number', 'date', 'datetime', 'select', 'file', 'url', 'email', 'ref', 'multiref'];
const TYPES: Record<Part, readonly string[]> = {
  text: WORDS,
  image: ['image', 'gallery', 'url'],
  href: ['url', 'email', 'text', 'file', 'image', 'ref'],
  alt: ['text', 'longtext', 'select', 'ref', 'multiref'],
};
const SYSTEM_OF: Record<Part, readonly string[]> = {
  text: ['$title', '$author', '$published_at', '$updated_at', '$url', '$index'],
  image: [],
  href: ['$url'],
  alt: ['$title'],
};

/** Formatted text with headings and lists only fits a text block. */
const fits = (part: Part, kind: Node['kind'], type: string) =>
  TYPES[part].includes(type) || (part === 'text' && kind === 'text' && type === 'richtext');

export function partsOf(kind: Node['kind']): Part[] {
  if (kind === 'text') return ['text'];
  if (kind === 'heading' || kind === 'link' || kind === 'button') return ['text', 'href'];
  if (kind === 'image') return ['image', 'alt'];
  return kind === 'embed' ? ['href', 'text'] : [];
}

/** The items around a block, the nearest first. One of a collection hides those further out. */
export function scopesAt(page: Pick<Page, 'root' | 'collectionId'>, id: string, all: readonly Collection[]): Scope[] {
  const out: Scope[] = [];
  const add = (collection: Collection | undefined, listed: boolean, row?: Field) => {
    if (collection && !out.some((scope) => scope.collection === collection)) out.push({ collection, listed, ...(row && { row }) });
  };
  const by = (slug: string | undefined) => all.find((c) => c.slug === slug);
  for (const { binding } of listsAround(page.root, id).reverse()) {
    const from = by(binding?.collection);
    const row = binding?.field ? from?.fields.find((f) => f.key === binding.field) : undefined;
    if (row?.type === 'multiref') add(by(row.options.collection), true);
    else add(from, true, row);
  }
  add(all.find((c) => c.id === page.collectionId), false);
  return out;
}

/** What `part` of a block can show from the item of `scope`, in groups. */
export function sourcesFor(part: Part, kind: Node['kind'], { collection, row, listed }: Scope, all: readonly Collection[]): SourceGroup[] {
  const own: Source[] = [];
  const groups: SourceGroup[] = [{ name: collection.singular || collection.name, sources: own }];
  if (row) {
    const sources =
      row.type === 'gallery'
        ? part === 'image' ? [{ source: row.key, name: t('panels.design.bind.this_image'), type: 'image' }] : []
        : (row.options.fields ?? []).flatMap((f) => (fits(part, kind, f.type) ? [{ source: `${row.key}.${f.key}`, name: f.name, type: f.type }] : []));
    groups.unshift({ name: t('panels.design.bind.each_of', { name: row.name }), sources });
  }
  for (const f of collection.fields) {
    if (f === row) continue;
    // The title goes by its own name, and follows when another field becomes the title.
    if (f.key === collection.titleField) continue;
    if (fits(part, kind, f.type)) own.push({ source: f.key, name: f.name, type: f.type });
    const target = f.type === 'ref' || f.type === 'multiref' ? all.find((c) => c.slug === f.options.collection) : undefined;
    if (!target) continue;
    const inner = target.fields.flatMap((t) =>
      t.key !== target.titleField && t.type !== 'ref' && t.type !== 'multiref' && fits(part, kind, t.type)
        ? [{ source: `${f.key}.${t.key}`, name: t.name, type: t.type }]
        : [],
    );
    if (inner.length) groups.push({ name: f.name, sources: inner });
  }
  const title = collection.fields.find((f) => f.key === collection.titleField)?.name;
  const system = SYSTEM_OF[part].flatMap((source) => {
    if (source === '$index' && !listed) return [];
    const [name, type] = SYSTEM[source];
    return [{ source, name: source === '$title' ? (title ?? name) : name, type }];
  });
  own.unshift(...system.filter((s) => s.source === '$title' || s.source === '$url' && part === 'href'));
  const rest = system.filter((s) => !own.includes(s));
  if (rest.length) groups.push({ name: t('panels.design.bind.every', { singular: (collection.singular || t('collections.model.item')).toLowerCase() }), sources: rest });
  return groups.filter((g) => g.sources.length);
}

/** The field that gives a part of a block its value. */
export function partSource(node: Pick<Node, 'kind' | 'binding'>, part: Part): string | undefined {
  const { field, href, props } = node.binding ?? {};
  if (part === 'href') return props?.href ?? href;
  if (part === 'alt') return props?.alt;
  if (part === 'image') return props?.src ?? field;
  return node.kind === 'embed' ? props?.label : (props?.label ?? field);
}

/** The title field and `$title` are the same thing. */
export function sameSource(collection: Collection | undefined, a: string | undefined, b: string): boolean {
  const plain = (s: string | undefined) => (s && s === collection?.titleField ? '$title' : s);
  return plain(a) === plain(b);
}

/** Name and type of a source. Null when the collection has no such field any more. */
export function describeSource(source: string, collection: Collection | undefined, all: readonly Collection[]): Source | null {
  if (source in SYSTEM) {
    const title = source === '$title' && collection?.fields.find((f) => f.key === collection.titleField)?.name;
    return { source, name: title || SYSTEM[source][0], type: SYSTEM[source][1] };
  }
  const [key, sub] = source.split('.');
  const field = collection?.fields.find((f) => f.key === key);
  if (!field) return null;
  if (!sub) return { source, name: field.name, type: field.type };
  const target = all.find((c) => c.slug === field.options.collection);
  const inner = field.options.fields?.find((f) => f.key === sub);
  const found = inner ? { name: inner.name, type: inner.type } : describeSource(sub, target, all);
  return found && { source, name: `${field.name}: ${found.name}`, type: found.type };
}

export const nameSource = (source: string, collection: Collection | undefined, all: readonly Collection[]): string =>
  describeSource(source, collection, all)?.name ?? sourceName(source);

function without(node: Node, part: Part): Binding | null {
  if (!node.binding) return null;
  const { field, href, props, ...rest } = node.binding;
  const next: Binding = { ...rest };
  const left = { ...props };
  if (part === 'text') delete left.label, delete left.datetime;
  if (part === 'image') delete left.src;
  if (part === 'href') delete left.href;
  if (part === 'alt') delete left.alt;
  if (field && part !== (node.kind === 'image' ? 'image' : 'text')) next.field = field;
  if (href && part !== 'href') next.href = href;
  if (Object.keys(left).length) next.props = left;
  return next.field || next.href || next.props ? next : null;
}

const isDate = (type: string) => type === 'date' || type === 'datetime';

/** The formats that suit a type of value. */
export function formatsFor(type: string | undefined): { value: Format; label: string }[] {
  if (type && isDate(type)) {
    return [
      { value: 'date:long', label: t('panels.design.bind.4_march_2027') },
      { value: 'date:medium', label: t('panels.design.bind.4_mar_2027') },
      { value: 'date:iso', label: '2027-03-04' },
    ];
  }
  if (type !== 'number') return [];
  return [
    { value: 'number:0', label: '1,235' },
    { value: 'number:2', label: '1,234.50' },
  ];
}

export function setFormat(node: Node, value: string): Op[] {
  const format = (node.props as { format?: string }).format;
  if ((format ?? '') === value) return [];
  return [value ? ({ op: 'set', id: node.id, prop: 'format', value } as Op) : { op: 'unset', id: node.id, prop: 'format' }];
}

/** Show `source` in a part of a block. The other parts stay when they read the same collection. */
export function bindPart(node: Node, part: Part, collection: string, { source, type }: Pick<Source, 'source' | 'type'>): Op[] {
  const kept = node.binding?.collection === collection ? without(node, part) : null;
  const binding: Binding = { ...kept, collection };
  const props: { [P in BoundProp]?: string } = { ...binding.props };
  const ops: Op[] = [];
  if (part === 'text') {
    if (node.kind === 'embed') props.label = source;
    else binding.field = source;
    if (isDate(type) && node.kind !== 'embed') props.datetime = source;
    const format = (node.props as { format?: string }).format;
    if (isDate(type) && !format?.startsWith('date:')) ops.push(...setFormat(node, node.kind === 'embed' ? '' : 'date:long'));
    else if (!isDate(type) && !(type === 'number' && format?.startsWith('number:'))) ops.push(...setFormat(node, ''));
  } else {
    // One name for the address: `href` is how older pages wrote it.
    if (part === 'href') delete binding.href;
    if (part === 'image') delete binding.field;
    props[part === 'image' ? 'src' : part] = source;
  }
  if (Object.keys(props).length) binding.props = props;
  return [{ op: 'set_binding', id: node.id, binding }, ...ops];
}

const escaped = (text: string) => text.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');

/** Stop showing a field in a part of a block, and keep what it shows now as the block's own. */
export function unbindPart(node: Node, part: Part, shown: Shown | undefined): Op[] {
  const { id, kind } = node;
  const ops: Op[] = [{ op: 'set_binding', id, binding: without(node, part) }];
  const set = (prop: string, value: unknown) => ops.push({ op: 'set', id, prop, value } as Op);
  if (part === 'text') ops.push(...setFormat(node, ''));
  if (!shown || shown.hidden) return ops;
  if (part === 'href' && shown.href) set('href', shown.href);
  if (part === 'alt' && shown.image) set('alt', shown.image.alt);
  if (part === 'image' && shown.image) {
    set('src', shown.image.src);
    set('alt', shown.image.alt);
  }
  if (part === 'text' && shown.text) {
    const textual = kind === 'heading' || kind === 'text';
    // Its lines were kept apart by the field. Alone, the block does that with line breaks.
    const html = !textual ? '' : shown.rich ? shown.text : shown.lines ? escaped(shown.text).replace(/\n/g, '<br>') : '';
    const whole = html !== '' && clipUtf8(html) === html;
    const plain = shown.rich ? shown.text.replace(/<[^>]+>/g, ' ').replace(/\s+/g, ' ').trim() : shown.text;
    set(kind === 'button' ? 'label' : 'text', whole ? html : clipUtf8(plain));
    if (whole) set('rich', true);
    else if (textual && node.props.rich) ops.push({ op: 'unset', id, prop: 'rich' });
  }
  return ops;
}

const isRows = (value: Shown | Rows | undefined): value is Rows => !!value && 'rows' in value;

/** What the first copy of a block shows now. */
export function shownAt(bound: Bound | null | undefined, root: Node, id: string): Shown | undefined {
  let maps: Values[] = bound ? [bound.nodes] : [];
  for (const list of listsAround(root, id)) {
    maps = maps.flatMap((values) => {
      const found = values[list.id];
      return isRows(found) ? found.rows : [];
    });
  }
  const all = maps.map((values) => values[id]).filter((value): value is Shown => !!value && !isRows(value));
  return all.find((value) => !value.hidden) ?? all[0];
}

/** A tree that shows each source once, for the item the block shows now. Ask `/bound` for it. */
export function sampleTree(page: Pick<Page, 'root'>, node: Node, part: Part, groups: readonly { collection: string; sources: Source[] }[]): Node {
  const format = (type: string) => (isDate(type) ? { format: 'date:long' } : {});
  let children = groups.flatMap(({ collection, sources }) =>
    sources.map(({ source, type }): Node => {
      const id = `${collection}:${source}`;
      const binding: Binding = { collection };
      if (part === 'image') binding.props = { src: source };
      else if (part === 'href') binding.props = { href: source };
      else binding.field = source;
      const kind = part === 'image' ? 'image' : part === 'href' ? 'link' : 'text';
      const props = part === 'href' || part === 'image' ? {} : { text: '', ...format(type) };
      return { id, kind, props, binding, children: [] } as Node;
    }),
  );
  for (const list of listsAround(page.root, node.id).reverse()) {
    const binding = list.binding && { ...list.binding, list: { ...list.binding.list, per_page: undefined, limit: 1 } };
    children = [{ ...list, binding, children } as Node];
  }
  return { id: page.root.id, kind: 'page', props: {}, children };
}
