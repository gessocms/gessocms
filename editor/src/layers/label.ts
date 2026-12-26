import { blockLabel, kindLabel } from '../canvas/kinds';
import { mainSource, sourceName } from '../canvas/names';
import type { Parts } from '../parts/parts';
import type { Values } from '../blocks/addons';
import type { Node } from '../state';

function ownString(props: object, key: string): string | undefined {
  const v: unknown = Object.getOwnPropertyDescriptor(props, key)?.value;
  return typeof v === 'string' ? v : undefined;
}

const SIGNS: Record<string, string> = { amp: '&', lt: '<', gt: '>', quot: '"', nbsp: ' ' };

function clip(v: string | undefined, rich?: unknown): string {
  // Formatting inside a line does not part its words.
  let t = v?.replace(/<\/?(?:a|b|i|u|s|em|strong|mark|code|su[bp])\b[^>]*>/g, '').replace(/<[^>]+>/g, ' ');
  if (rich) t = t?.replace(/&(\w+);/g, (all, name) => SIGNS[name] ?? all);
  t = t?.replace(/\s+/g, ' ').trim();
  return t ? t.slice(0, 80) : '';
}

/** By which people know a block of an add-on. */
function firstWords(fields: Values = {}): string {
  const all = Object.values(fields);
  return all.map(({ text }) => text?.trim()).find(Boolean) ?? all.flatMap(({ list = [] }) => list.map(firstWords)).find(Boolean) ?? '';
}

export function extraText(node: Node): string {
  const source = mainSource(node);
  // A button with fixed words and a bound address is known by its words.
  if (node.kind === 'collection-list') return node.binding ? sourceName(source || node.binding.collection) : '';
  if (source && source !== (node.binding?.props?.href ?? node.binding?.href)) return `{${sourceName(source)}}`;
  switch (node.kind) {
    case 'heading':
    case 'text':
      return clip(ownString(node.props, 'text'), node.props.rich);
    case 'link':
    case 'accordion':
    case 'icon':
    case 'video':
    case 'table':
    case 'code':
    case 'audio':
      return clip(ownString(node.props, 'text'));
    case 'button':
      return clip(ownString(node.props, 'label'));
    case 'image':
      return clip(ownString(node.props, 'alt'));
    case 'embed':
      return clip(ownString(node.props, 'text')) || clip(ownString(node.props, 'href'));
    case 'addon':
      return clip(firstWords(node.props.fields));
    case 'section':
    case 'container':
      return clip(ownString(node.props, 'called'));
    case 'page':
    case 'columns':
    case 'button-group':
    case 'gallery':
    case 'social-links':
    case 'divider':
    case 'form':
    case 'logo':
    case 'menu':
    case 'list':
    case 'quote':
    case 'tabs':
    case 'spacer':
    case 'breadcrumbs':
    case 'contents':
    case 'search':
    case 'modes':
    case 'languages':
    case 'part':
      return '';
    default: {
      const unhandled: never = node;
      void unhandled;
      return '';
    }
  }
}

/** `parts` has the names of the shared parts. */
export function nodeLabel(node: Node, parts?: Parts): string {
  if (node.kind === 'part') return parts?.[node.props.part]?.name ?? kindLabel(node.kind);
  const kind = blockLabel(node);
  const extra = extraText(node);
  return extra ? `${kind} · ${extra}` : kind;
}
