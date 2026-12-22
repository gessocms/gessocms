import { makeBlock } from '../../layers/blocks';
import type { Binding, Node, Op } from '../../state';
import { host } from './host';

export interface Field { key: string; name: string; type: string }
export interface Collection { slug: string; name: string; fields: Field[] }

/** Most items one list may show, as in gesso-core. */
const MAX_ITEMS = 1000;

export function collectionsFrom(data: unknown): Collection[] {
  const { isRecord } = host();
  const rows = isRecord(data) && Array.isArray(data.collections) ? data.collections : [];
  return rows.flatMap((c) =>
    isRecord(c) && typeof c.slug === 'string' && typeof c.name === 'string' && Array.isArray(c.fields)
      ? [{ slug: c.slug, name: c.name, fields: c.fields.filter((f): f is Field => isRecord(f) && typeof f.key === 'string' && typeof f.name === 'string' && typeof f.type === 'string') }]
      : [],
  );
}

let known: { siteId: string; all: Collection[] } | null = null;

/** The last collections read, so moving between blocks does not flash an empty picker. */
export function knownCollections(siteId: string | undefined): Collection[] | null {
  return known && known.siteId === siteId ? known.all : null;
}

export async function loadCollections(siteId: string, get: typeof fetch = fetch): Promise<Collection[]> {
  const res = await get(`/api/editor/sites/${encodeURIComponent(siteId)}/collections`);
  if (!res.ok) throw new Error(`The server answered ${res.status}.`);
  const all = collectionsFrom(await res.json());
  known = { siteId, all };
  return all;
}

/** The collection list a node repeats in, if any. Only the outermost list publishes items. */
export function listAround(root: Node, id: string): Node | null {
  const inside = (n: Node): boolean => n.id === id || n.children.some(inside);
  const child = root.children.find(inside);
  if (!child || child.id === id) return null;
  return child.kind === 'collection-list' ? child : listAround(child, id);
}

/** Fields a block can show. */
export function shows(kind: Node['kind'], fields: readonly Field[]): Field[] {
  if (kind === 'image') return fields.filter((f) => f.type === 'image');
  if (!['heading', 'text', 'link', 'button'].includes(kind)) return [];
  return fields.filter((f) => f.type !== 'image' && f.type !== 'ref');
}

/** Fields that can hold an address. */
export const addresses = (fields: readonly Field[]): Field[] => fields.filter((f) => f.type === 'text');

function bind(kind: Extract<Node['kind'], 'heading' | 'text' | 'image'>, slug: string, field: Field | undefined): Node[] {
  if (!field) return [];
  const node = makeBlock(kind);
  if (node.kind === 'heading') node.props = { text: '', level: 3 };
  if (node.kind === 'text') node.props = { text: '' };
  return [{ ...node, binding: { collection: slug, field: field.key } }];
}

/** A first layout for the items of a collection: its image, title and first other text. */
function starterItem({ slug, fields }: Collection): Node {
  const title = fields.find((f) => f.type === 'text');
  const item = makeBlock('container');
  item.children = [
    ...bind('image', slug, fields.find((f) => f.type === 'image')),
    ...bind('heading', slug, title),
    ...bind('text', slug, shows('text', fields).find((f) => f !== title)),
  ];
  return item;
}

/** Point a list at a collection. Blocks inside keep the fields the new collection also has. */
export function chooseCollection(list: Node, next: Collection): Op[] {
  const { list: settings } = list.binding ?? {};
  const ops: Op[] = [{ op: 'set_binding', id: list.id, binding: { collection: next.slug, ...(settings ? { list: settings } : {}) } }];
  const visit = (node: Node) => {
    if (node.binding) {
      const { field, href } = node.binding;
      const binding: Binding = { collection: next.slug };
      if (field && shows(node.kind, next.fields).some((f) => f.key === field)) binding.field = field;
      if (href && addresses(next.fields).some((f) => f.key === href)) binding.href = href;
      ops.push({ op: 'set_binding', id: node.id, binding: binding.field || binding.href ? binding : null });
    }
    node.children.forEach(visit);
  };
  list.children.forEach(visit);
  if (!list.children.length) ops.push({ op: 'insert', parent: list.id, index: 0, node: starterItem(next) });
  return ops;
}

/** How many items a list shows. Empty means all of them. */
export function limitItems(list: Node, value: string): Op[] {
  if (!list.binding) return [];
  const { list: settings, ...binding } = list.binding;
  const { limit: before, ...rest } = settings ?? {};
  const limit = value.trim() ? Math.min(Math.max(Math.round(Number(value)) || 1, 1), MAX_ITEMS) : undefined;
  if (limit === before) return [];
  const next = limit === undefined ? rest : { ...rest, limit };
  return [{ op: 'set_binding', id: list.id, binding: Object.keys(next).length ? { ...binding, list: next } : binding }];
}

/** Show a field, or link to one. An empty key goes back to the block's own text or address. */
export function bindField(node: Node, list: Node, part: 'field' | 'href', key: string): Op[] {
  const collection = list.binding?.collection;
  if (!collection) return [];
  const binding: Binding = { ...node.binding, collection, [part]: key || undefined };
  if (!binding.field) delete binding.field;
  if (!binding.href) delete binding.href;
  return [{ op: 'set_binding', id: node.id, binding: binding.field || binding.href ? binding : null }];
}
