/** Edits of a page in words, for the question what to do about a conflict. */
import { kindLabel } from '../canvas/kinds';
import { ownText } from '../parts/ownText';
import { findNode } from '../state/find';
import type { Binding, Node, Op } from '../state/types';
import { fieldOf, nodeOf, type Item } from './persist';
import type { Overlap } from './queue';
import type { Side } from './SaveStatus';
import { t } from '../words';

const plain = (text: string) =>
  text
    .replace(/<br\s*\/?>/g, '\n')
    .replace(/<[^>]+>/g, '')
    .trim();

function textOf(node: Node): string {
  const { text, label } = node.props as { text?: unknown; label?: unknown };
  const own = [text, label].find((v): v is string => typeof v === 'string' && !!v) ?? '';
  return [plain(own), ...node.children.map(textOf)].filter(Boolean).join('\n');
}

const source = (binding: Binding | null | undefined) => {
  if (!binding) return t('api.pageEdits.none');
  const { collection, field, href, props = {}, list = {} } = binding;
  // As in "sort: published desc" or "limit: 3".
  const settings = Object.entries(list).map(([name, v]) => `${name.replace('_', ' ')}: ${Array.isArray(v) ? v.map((x) => Object.values(x).join(' ')).join(', ') : v}`);
  return [collection, field, href, ...Object.values(props), ...settings].filter(Boolean).join(' / ');
};

function valueOf(op: Op): string {
  switch (op.op) {
    case 'insert':
      return textOf(op.node) || t('api.pageEdits.new', { kind: kindLabel(op.node.kind) });
    case 'remove':
      return t('api.pageEdits.removed');
    case 'move':
      return t('api.pageEdits.moved');
    case 'set':
    case 'set_style':
      return plain(typeof op.value === 'object' ? ownText(op.value) : String(op.value));
    case 'set_content':
      return plain(op.content ?? '');
    case 'set_binding':
      return source(op.binding);
    default:
      return t('api.pageEdits.cleared');
  }
}

function theirValue(node: Node, field: string): string {
  if (field === 'block') return t('api.pageEdits.moved_or_changed');
  if (field === 'text') return plain(textOf({ ...node, children: [] } as Node));
  if (field === 'binding') return source(node.binding);
  const style = field.startsWith('style.');
  const from: object = style ? (node.style ?? {}) : node.props;
  if (field === 'own' && node.kind === 'part') return plain(ownText(node.props.own ?? {})) || t('api.pageEdits.none');
  return String(Reflect.get(from, style ? field.slice(6) : field) ?? '') || t('api.pageEdits.none');
}

/** `style.mobile:font-size` reads as "font size (mobile)". */
export function fieldLabel(field: string): string {
  if (field === 'block') return 'position';
  if (field === 'binding') return 'collection';
  const [, device, name] = /^(?:style\.)?(?:(tablet|mobile):)?(.*)$/.exec(field)!;
  if (name === 'own') return t('api.pageEdits.own_words');
  return name.replaceAll('-', ' ').replace(/^(hover|focus):(.*)/, '$2 ($1)') + (device ? ` (${device})` : '');
}

/** What the two edits have in common, as in "Paragraph text" or "Heading font size (mobile)". */
export function overlapLabel(kind: string, field: string): string {
  const name = `${kind === 'text' ? 'paragraph' : kindLabel(kind)} ${fieldLabel(field)}`;
  return name[0].toUpperCase() + name.slice(1);
}

/** Everything typed or set and not saved, for pasting somewhere safe. */
export function copyText(waiting: readonly Item[]): string {
  const last = new Map<string, string>();
  for (const op of waiting.flatMap((item) => item.patch)) {
    const field = fieldOf(op);
    if (op.op === 'set' && op.prop === 'rich') continue;
    const value = valueOf(op);
    last.set(`${nodeOf(op)} ${field}`, field === 'text' || field === 'block' ? value : `${fieldLabel(field)}: ${value}`);
  }
  return [...last.values()].join('\n\n');
}

/** Both versions of something that two people changed. */
export function sideOf(overlap: Overlap, waiting: readonly Item[], root: Node): Side {
  const mine = waiting
    .flatMap((item) => item.patch)
    .filter((op) => nodeOf(op) === overlap.node && fieldOf(op) === overlap.field && !(op.op === 'set' && op.prop === 'rich'))
    .at(-1);
  const node = findNode(root, overlap.node);
  return {
    what: node ? overlapLabel(node.kind, overlap.field) : t('api.pageEdits.deleted_block'),
    mine: mine ? valueOf(mine) || t('api.pageEdits.empty') : t('api.pageEdits.changed'),
    theirs: node ? theirValue(node, overlap.field) || t('api.pageEdits.empty') : t('api.pageEdits.deleted'),
  };
}
