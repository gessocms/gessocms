import { kindLabel } from '../canvas/kinds';
import type { Node } from '../state';

export function extraText(node: Node): string {
  const p = node.props;
  for (const key of ['text', 'label', 'alt'] as const) {
    const v = p[key];
    if (typeof v === 'string' && v.trim()) return v.trim();
  }
  return '';
}

export function nodeLabel(node: Node): string {
  const kind = kindLabel(node.kind);
  const extra = extraText(node);
  return extra ? `${kind} · ${extra}` : kind;
}
