import type { BlockKind } from '../../blocks/registry';
import { makeBlock } from '../../layers/blocks';
import type { Node, Op, StyleKey } from '../../state';
import { bindPart, sourcesFor, type Part, type Scope, type Source } from './bind';
import { t } from '../../words';

export type LayoutId = 'cards' | 'rows' | 'grid' | 'links';
export const LAYOUTS: readonly { id: LayoutId; name: string; path: string }[] = [
  { id: 'cards', name: t('panels.design.layouts.cards'), path: 'M2 3h16v18H2zM22 3h16v18H22zM2 10h16M22 10h16M5 14h8M25 14h8M5 17h10M25 17h10' },
  { id: 'rows', name: t('panels.design.layouts.rows'), path: 'M2 4h7M14 4h24M14 7h16M2 12h7M14 12h24M14 15h16M2 20h7M14 20h24' },
  { id: 'grid', name: t('panels.design.layouts.pictures'), path: 'M2 3h10v9H2zM15 3h10v9H15zM28 3h10v9H28zM2 16h8M15 16h8M28 16h8M2 19h5M15 19h5M28 19h5' },
  { id: 'links', name: t('panels.design.layouts.links'), path: 'M2 5h20M2 10h26M2 15h16M2 20h23' },
];

type Style = Partial<Record<StyleKey, string>>;

const COLUMN: Style = { display: 'flex', 'flex-direction': 'column' };
const MUTED: Style = { margin: '0', color: 'var(--site-muted, inherit)' };
const LINE = '1px solid var(--site-line, #d8d6cf)';
const LISTS: Record<LayoutId, Style> = {
  cards: { display: 'grid', 'grid-template-columns': '1fr 1fr 1fr', gap: '24px', 'tablet:grid-template-columns': '1fr 1fr', 'mobile:grid-template-columns': '1fr' },
  grid: { display: 'grid', 'grid-template-columns': '1fr 1fr 1fr', gap: '32px 24px', 'mobile:grid-template-columns': '1fr 1fr', 'mobile:gap': '20px 16px' },
  rows: { ...COLUMN, gap: '0px' },
  links: { ...COLUMN, gap: '8px' },
};
/** What a layout decides about the list itself. Everything else, such as its width, stays. */
const DECIDED = [...new Set(Object.values(LISTS).flatMap((style) => Object.keys(style) as StyleKey[]))];

const SHORT = ['summary', 'excerpt', 'description', 'intro', 'lead', 'teaser', 'subtitle'];

/** The fields that tell most about an item. */
function pick(scope: Scope) {
  const { row, collection } = scope;
  const from = (part: Part, kind: Node['kind']) => {
    const groups = sourcesFor(part, kind, scope, []);
    return row ? (groups[0]?.sources ?? []).filter((s) => s.source.startsWith(row.key)) : groups.flatMap((g) => g.sources);
  };
  const words = from('text', 'text');
  const own = words.filter((s) => !s.source.startsWith('$'));
  const title = row ? own.find((s) => s.type === 'text') : words.find((s) => s.source === '$title');
  const plain = own.filter((s) => s !== title && (s.type === 'longtext' || s.type === 'text'));
  const address = from('href', 'link');
  return {
    title,
    image: from('image', 'image').find((s) => s.type !== 'url'),
    text: plain.find((s) => SHORT.includes(s.source)) ?? plain.find((s) => s.type === 'longtext') ?? (row ? plain[0] : undefined),
    day: own.find((s) => s.type === 'date' || s.type === 'datetime'),
    // Without pages of their own, items can still point somewhere.
    href: (!row && collection.route ? address.find((s) => s.source === '$url') : undefined) ?? address.find((s) => s.type === 'url'),
  };
}

function block(kind: Node['kind'], style: Style, children: Node[] = [], props?: object): Node {
  const made = makeBlock(kind as BlockKind);
  return { ...made, props: props ?? made.props, style, children } as Node;
}

function show(node: Node, scope: Scope, part: Part, source: Source): Node {
  return bindPart(node, part, scope.collection.slug, source).reduce((next, op): Node => {
    if (op.op === 'set_binding') return { ...next, binding: op.binding ?? undefined };
    return op.op === 'set' ? ({ ...next, props: { ...next.props, [op.prop]: op.value } } as Node) : next;
  }, node);
}

/** The blocks of one item, laid out from the fields its collection has. */
export function layoutItem(id: LayoutId, scope: Scope): Node[] {
  const { title, image, text, day, href } = pick(scope);
  const link = (style: Style, source: Source) => {
    const made = show(block('link', style, [], { text: '' }), scope, 'text', source);
    return href ? show(made, scope, 'href', href) : made;
  };
  const words = (source: Source | undefined, style: Style) =>
    source ? [show(block('text', style, [], { text: '' }), scope, 'text', source)] : [];
  const heading = (level: number, size: string): Node[] => {
    if (!title) return [];
    const style: Style = { margin: '0', 'font-size': size, 'line-height': '1.3' };
    const look: Style = { color: 'inherit', 'text-decoration': 'none' };
    if (href) return [block('heading', style, [link(look, title)], { text: '', level })];
    return [show(block('heading', style, [], { text: '', level }), scope, 'text', title)];
  };
  const picture = (style: Style): Node[] => {
    if (!image) return [];
    const made = show(block('image', { width: '100%', 'object-fit': 'cover', ...style }), scope, 'image', image);
    return [title && !scope.row ? show(made, scope, 'alt', title) : made];
  };
  const date = words(day, { ...MUTED, 'font-size': '0.875rem' });
  // A gallery is only pictures.
  if (scope.row?.type === 'gallery') return picture({ 'aspect-ratio': '4 / 3' });
  switch (id) {
    case 'cards':
      return [block('container', { ...COLUMN, gap: '12px', padding: '20px', border: LINE, 'border-radius': '12px' }, [
        ...picture({ 'aspect-ratio': '16 / 9', 'border-radius': '6px' }), ...date, ...heading(3, '1.25rem'), ...words(text, MUTED),
      ])];
    case 'grid':
      return [block('container', { ...COLUMN, gap: '10px' }, [
        ...picture({ 'aspect-ratio': '4 / 3', 'border-radius': '8px' }), ...heading(3, '1.0625rem'), ...date,
      ])];
    case 'rows':
      return [block('container', { display: 'flex', gap: '4px 32px', padding: '20px 0', 'border-bottom': LINE, 'mobile:flex-direction': 'column' }, [
        ...words(day, { ...MUTED, 'font-size': '0.875rem', 'line-height': '1.75rem', width: '9rem', 'flex-shrink': '0' } as Style),
        block('container', { ...COLUMN, gap: '6px', 'min-width': '0' }, [...heading(3, '1.25rem'), ...words(text, MUTED)]),
      ])];
    case 'links':
      return title ? [link({}, title)] : [];
  }
}

/** Lay a list out anew: the blocks in it are replaced, and undo brings them back. */
export function applyLayout(list: Node, scope: Scope, id: LayoutId = bestLayout(scope)): Op[] {
  const want = LISTS[id];
  const style: Op[] = DECIDED.flatMap((prop): Op[] => {
    const value = want[prop];
    if (value) return list.style?.[prop] === value ? [] : [{ op: 'set_style', id: list.id, prop, value }];
    return list.style?.[prop] === undefined ? [] : [{ op: 'unset_style', id: list.id, prop }];
  });
  return [
    ...list.children.map((child): Op => ({ op: 'remove', id: child.id })),
    ...layoutItem(id, scope).map((node, index): Op => ({ op: 'insert', parent: list.id, index, node })),
    ...style,
  ];
}

/** Cards, unless there is little to put on one. */
export function bestLayout(scope: Scope): LayoutId {
  const { image, text, day } = pick(scope);
  if (scope.row?.type === 'gallery') return 'grid';
  if (image) return text ? 'cards' : 'grid';
  return text || day ? 'rows' : 'links';
}
