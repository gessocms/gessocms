import type { Node } from '../state/types';
import { t } from '../words';

const isBox = (node: Node) => node.kind === 'section' || node.kind === 'container';

function words(node: Node): string {
  const { props } = node;
  const text = 'text' in props ? props.text : 'label' in props ? props.label : 'alt' in props ? props.alt : '';
  return typeof text === 'string' ? text.replace(/<[^>]+>/g, ' ').replace(/\s+/g, ' ').trim() : '';
}

function first(node: Node, fits: (node: Node) => boolean): string {
  if (fits(node) && words(node)) return words(node);
  for (const child of node.children) {
    const found = first(child, fits);
    if (found) return found;
  }
  return '';
}

/** The parts a page is made of from top to bottom, named by what people read in them first. */
export function sections(root: Node): { node: Node; name: string }[] {
  let parts = root.children;
  // A box around everything is no part of its own.
  while (parts.length === 1 && isBox(parts[0]) && parts[0].children.length && parts[0].children.every(isBox)) {
    parts = parts[0].children;
  }
  const taken = new Map<string, number>();
  return parts.map((node, i) => {
    const text = first(node, (n) => n.kind === 'heading') || first(node, () => true);
    const name = text.length > 60 ? text.slice(0, 59).trimEnd() + '…' : text || t('pages.sections.section', { value: i + 1 });
    const count = (taken.get(name) ?? 0) + 1;
    taken.set(name, count);
    return { node, name: count > 1 ? `${name} (${count})` : name };
  });
}
