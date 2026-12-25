/** Blocks on the clipboard: as the page stores them for Gesso, and as words for everywhere else. */
import type { Node } from '../state/types';

export const MARK = 'data-gesso';

/** The words of a block and of all in it, for somewhere that knows no blocks. */
export function plainWords(node: Node): string {
  const own = /^(heading|text|button|link)$/.test(node.kind) ? ownWords(node) : '';
  return [own, ...node.children.map(plainWords)].filter(Boolean).join('\n');
}
function ownWords(node: Node): string {
  const { text, label } = node.props as { text?: string; label?: string };
  const holder = document.createElement('template');
  holder.innerHTML = text ?? '';
  return label || (holder.content.textContent ?? '');
}

/** As the page stores it. The canvas shows the blocks of a shared part in its place. */
const stored = ({ id, kind, props, style, binding, children }: Node): object => ({
  id, kind, props, style, ...(binding && { binding }), children: kind === 'part' ? [] : children.map(stored),
});

export function clipOf(nodes: Node[]): { html: string; text: string } {
  const text = nodes.map(plainWords).join('\n');
  const holder = document.createElement('div');
  holder.setAttribute(MARK, JSON.stringify(nodes.length === 1 ? stored(nodes[0]!) : nodes.map(stored)));
  holder.textContent = text;
  return { html: holder.outerHTML, text };
}

/** What was copied, before it is read as blocks. */
export function clipped(html: string): unknown[] {
  try {
    const holder = new DOMParser().parseFromString(html, 'text/html').querySelector(`[${MARK}]`);
    const raw: unknown = JSON.parse(holder?.getAttribute(MARK) ?? '');
    return Array.isArray(raw) ? raw : [raw];
  } catch {
    return [];
  }
}
