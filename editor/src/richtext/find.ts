import type { Node } from 'prosemirror-model';
import { Plugin, PluginKey, TextSelection, type EditorState } from 'prosemirror-state';
import { Decoration, DecorationSet, type EditorView } from 'prosemirror-view';

type Found = { query: string; hits: { from: number; to: number }[]; at: number; marks: DecorationSet };

const key = new PluginKey<Found>('find');
const none: Found = { query: '', hits: [], at: 0, marks: DecorationSet.empty };

/** Every place `query` stands in the text, whatever its case or accents. */
export function matches(doc: Node, query: string): { from: number; to: number }[] {
  const plain = (s: string) => s.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase();
  const needle = plain(query);
  const hits: { from: number; to: number }[] = [];
  if (!needle.trim()) return hits;
  doc.descendants((block, pos) => {
    if (!block.isTextblock) return true;
    let line = '';
    // Where each character of `line` starts and ends in the document.
    const starts: number[] = [];
    const ends: number[] = [];
    const add = (chars: string, from: number, size: number) => {
      // An accent of its own belongs to the letter before it.
      if (!chars && ends.length) ends[ends.length - 1] = from + size;
      line += chars;
      for (let i = 0; i < chars.length; i++) {
        starts.push(from);
        ends.push(from + size);
      }
    };
    block.forEach((node, offset) => {
      let at = pos + 1 + offset;
      if (!node.isText) return add('\ufffc', at, node.nodeSize);
      for (const char of node.text ?? '') {
        add(plain(char), at, char.length);
        at += char.length;
      }
    });
    for (let i = line.indexOf(needle); i >= 0; i = line.indexOf(needle, i + needle.length)) {
      hits.push({ from: starts[i], to: ends[i + needle.length - 1] });
    }
    return false;
  });
  return hits;
}

function build(doc: Node, query: string, at: number): Found {
  const hits = matches(doc, query);
  if (!hits.length) return { ...none, query };
  const now = Math.min(at, hits.length - 1);
  return {
    query,
    hits,
    at: now,
    marks: DecorationSet.create(doc, hits.map(({ from, to }, i) => Decoration.inline(from, to, { class: i === now ? 'rt-hit rt-hit--now' : 'rt-hit' }))),
  };
}

export const finder = new Plugin<Found>({
  key,
  state: {
    init: () => none,
    apply(tr, found) {
      const next = tr.getMeta(key) as { query: string; at: number } | undefined;
      if (next) return build(tr.doc, next.query, next.at);
      return tr.docChanged && found.query ? build(tr.doc, found.query, found.at) : found;
    },
  },
  props: { decorations: (state) => key.getState(state)?.marks },
});

export const found = (state: EditorState): Found => key.getState(state) ?? none;

/** Look for `query`, starting at the cursor. */
export function find(view: EditorView, query: string) {
  const from = view.state.selection.from;
  const first = matches(view.state.doc, query).findIndex((hit) => hit.to >= from);
  view.dispatch(view.state.tr.setMeta(key, { query, at: Math.max(0, first) }));
  show(view);
}

export function step(view: EditorView, by: 1 | -1) {
  const { hits, at, query } = found(view.state);
  if (!hits.length) return;
  view.dispatch(view.state.tr.setMeta(key, { query, at: (at + by + hits.length) % hits.length }));
  show(view);
}

/** Stop looking. The last hit stays selected, to go on from there. */
export function stopFinding(view: EditorView) {
  const { hits, at } = found(view.state);
  const tr = view.state.tr.setMeta(key, { query: '', at: 0 });
  if (hits[at]) tr.setSelection(TextSelection.create(tr.doc, hits[at].from, hits[at].to));
  view.dispatch(tr);
}

function show(view: EditorView) {
  view.dom.querySelector('.rt-hit--now')?.scrollIntoView({ block: 'center', behavior: 'instant' });
}
