import { kindLabel } from '../canvas/kinds';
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

export function extraText(node: Node): string {
  if (node.binding?.field && node.kind !== 'collection-list') return 'Item ' + node.binding.field.replace(/[-_]+/g, ' ');
  switch (node.kind) {
    case 'heading':
    case 'text':
      return clip(ownString(node.props, 'text'), node.props.rich);
    case 'link':
      return clip(ownString(node.props, 'text'));
    case 'button':
      return clip(ownString(node.props, 'label'));
    case 'image':
      return clip(ownString(node.props, 'alt'));
    case 'embed':
      return clip(ownString(node.props, 'text')) || clip(ownString(node.props, 'href'));
    case 'page':
    case 'section':
    case 'container':
    case 'collection-list':
      return '';
    default: {
      const unhandled: never = node;
      void unhandled;
      return '';
    }
  }
}

export function nodeLabel(node: Node): string {
  const kind = kindLabel(node.kind);
  const extra = extraText(node);
  return extra ? `${kind} · ${extra}` : kind;
}
