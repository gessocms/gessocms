import { kindLabel } from '../canvas/kinds';
import type { Node } from '../state';

function clip(v: string | undefined): string {
  const t = v?.trim();
  return t ? t.slice(0, 80) : '';
}

export function extraText(node: Node): string {
  switch (node.kind) {
    case 'heading':
    case 'text':
    case 'link':
      return clip(node.props.text);
    case 'button':
      return clip(node.props.label);
    case 'image':
      return clip(node.props.alt);
    default:
      return '';
  }
}

export function nodeLabel(node: Node): string {
  const kind = kindLabel(node.kind);
  const extra = extraText(node);
  return extra ? `${kind} · ${extra}` : kind;
}
