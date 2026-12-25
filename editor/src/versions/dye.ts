/** One page that shows what became of its words: new ones marked, lost ones crossed out. */
import type { Node } from '../state/types';
import { diffTrees } from './compareTrees';
import { tokenDiff } from './textDiff';

/** Around words that came, words that went, and the end of both. The canvas turns them into marks. */
export const CAME = '\uE000';
export const WENT = '\uE001';
export const END = '\uE002';

const TOKENS = /<[^>]*>|\s+|[^\s<]+|</g;
const TAG = /(<[^>]*>)/;

/** Wrap the words, never a tag. */
export const wrap = (html: string, mark: string) =>
  html.split(TAG).map((part, i) => (i % 2 || !part.trim() ? part : mark + part + END)).join('');

/** Whether every tag that opens in it closes in it. */
function whole(html: string): boolean {
  const open: string[] = [];
  for (const [, close, name] of html.matchAll(/<(\/?)([a-z][\w-]*)[^>]*>/gi)) {
    if (!close) {
      if (!/^(br|hr|img|input|wbr)$/i.test(name!)) open.push(name!);
    } else if (open.pop() !== name) return false;
  }
  return !open.length;
}

/** `side`: only what that one of the two says. */
export function dyeText(before: string, after: string, side?: 'was' | 'now'): string {
  const tokens = (text: string) => text.match(TOKENS) ?? [];
  return tokenDiff(tokens(before), tokens(after))
    .filter(({ kind }) => !side || kind === 'same' || kind === side)
    .map(({ kind, text }) =>
      kind === 'same' ? text : kind === 'now' ? wrap(text, CAME) : wrap(side || whole(text) ? text : text.split(TAG).filter((_, i) => !(i % 2)).join(' '), WENT))
    .join('');
}

const WORDS = ['text', 'label'] as const;

/** A block with other words. Words that a collection fills in are not the page's own. */
export function reword(node: Node, change: (text: string, key: string) => string): Node {
  const props: Record<string, unknown> = { ...node.props };
  for (const key of WORDS) if (typeof props[key] === 'string') props[key] = change(props[key] as string, key);
  return { ...node, props } as Node;
}
/** Everything of a block that is no words of its own. */
export const rest = ({ kind, props, style, binding, content }: Node) => {
  // What a page says itself in a shared part is marked in the blocks of the part.
  const { text, label, own, ...others } = props as Record<string, unknown>;
  const sorted = (of: object = {}) => Object.entries(of).sort(([a], [b]) => (a < b ? -1 : 1));
  return [kind, sorted(others), sorted(style), binding, content, typeof text, typeof label];
};
/**
 * What folds out stands open where something in it differs. Of tabs that differ in more than one,
 * every one is read below the other: next to each other only one can be.
 */
export function unfold(node: Node, differs: (id: string) => boolean): Node {
  const visit = (one: Node): [shown: Node, holds: boolean] => {
    const inside = one.children.map(visit);
    const holds = inside.filter(([, found]) => found).length;
    const shown = { ...one, children: inside.map(([child]) => child) } as Node;
    if (shown.kind === 'accordion' && holds) shown.props = { ...shown.props, open: true };
    return [(shown.kind === 'tabs' && holds > 1 ? { ...shown, kind: 'container' } : shown) as Node, holds > 0 || differs(one.id)];
  };
  return visit(node)[0];
}

const all = (node: Node, mark: string): Node => {
  const own = reword(node, (text) => wrap(text, mark));
  return { ...own, children: node.children.map((child) => all(child, mark)) } as Node;
};

export interface Dyed {
  root: Node;
  /** Blocks that differ in something other than words. */
  marks: string[];
  /** Whether anything differs. */
  changed: boolean;
}

/** `after`, with what changed since `before` marked and what is gone put back where it stood. */
export function dyeTree(before: Node, after: Node): Dyed {
  const found = diffTrees(before, after);
  const edited = new Map(found.filter((d) => d.kind === 'edited').map((d) => [d.after!.id, d]));
  const added = new Set(found.filter((d) => d.kind === 'added').map((d) => d.after!.id));
  const removed = new Set(found.filter((d) => d.kind === 'removed').map((d) => d.before!.id));
  const was = new Map<string, Node>();
  const index = (node: Node) => {
    was.set(node.id, node);
    node.children.forEach(index);
  };
  index(before);
  const marks = new Set(found.filter((d) => d.kind === 'moved').map((d) => d.after!.id));

  const gone = (node: Node): Node => {
    marks.add(node.id);
    // What moved out of it is shown where it is now.
    return { ...all({ ...node, children: [] }, WENT), children: node.children.filter((child) => removed.has(child.id)).map(gone) } as Node;
  };
  const visit = (node: Node): Node => {
    let shown = node;
    const old = edited.get(node.id)?.before;
    if (added.has(node.id)) {
      marks.add(node.id);
      shown = reword(node, (text) => wrap(text, CAME));
    } else if (old) {
      shown = reword(node, (text, key) => {
        const past = (old.props as Record<string, unknown>)[key];
        if (typeof past !== 'string' || past === text) return text;
        return dyeText(past, text);
      });
      if (JSON.stringify(rest(old)) !== JSON.stringify(rest(node))) marks.add(node.id);
    }
    const children = node.children.map(visit);
    // Back into its old place: behind the neighbour it had, or first.
    const siblings = was.get(node.id)?.children ?? [];
    siblings.forEach((child, i) => {
      if (!removed.has(child.id)) return;
      let at = 0;
      for (let j = i - 1; j >= 0 && !at; j--) at = children.findIndex((c) => c.id === siblings[j]!.id) + 1;
      children.splice(at, 0, gone(child));
    });
    return { ...shown, children } as Node;
  };
  const root = visit(after);
  return { root: unfold(root, (id) => marks.has(id) || edited.has(id)), marks: [...marks], changed: found.length > 0 };
}
