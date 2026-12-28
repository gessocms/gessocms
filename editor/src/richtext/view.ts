import { dropCursor } from 'prosemirror-dropcursor';
import { gapCursor } from 'prosemirror-gapcursor';
import { closeHistory, history } from 'prosemirror-history';
import { keymap } from 'prosemirror-keymap';
import { Slice, type Node } from 'prosemirror-model';
import { EditorState, NodeSelection, Plugin, PluginKey, TextSelection, type Transaction } from 'prosemirror-state';
import { tableEditing } from 'prosemirror-tables';
import { Decoration, DecorationSet, EditorView } from 'prosemirror-view';
import { clipboard } from './clipboard';
import { finder } from './find';
import { parse } from './html';
import { keys, typing } from './rules';
import { schema } from './schema';
import { slashMenu, type Block } from './slash';
import type { Uploads } from './uploads';
import { isFigure, nodeViews } from './views';
import { t } from '../words';

const held = new PluginKey<boolean>('held');

/** Keep the selection visible while a field beside the text has the focus. */
export const hold = (view: EditorView, on: boolean) => {
  if (!view.isDestroyed && !!held.getState(view.state) !== on) view.dispatch(view.state.tr.setMeta(held, on));
};

const holder = new Plugin<boolean>({
  key: held,
  state: { init: () => false, apply: (tr, on) => (tr.getMeta(held) as boolean | undefined) ?? on },
  props: {
    decorations(state) {
      const { from, to, empty } = state.selection;
      return held.getState(state) && !empty ? DecorationSet.create(state.doc, [Decoration.inline(from, to, { class: 'rt-held' })]) : null;
    },
  },
});

export interface Writer {
  name: string;
  /** Counted from 0. Without it, somebody is somewhere in the text. */
  paragraph?: number;
}
const writing = new PluginKey<DecorationSet>('writing');

/** Mark the paragraphs that others write in. The marks move along with the text. */
export function showWriters(view: EditorView, writers: readonly Writer[]) {
  if (!view.isDestroyed) view.dispatch(view.state.tr.setMeta(writing, writers));
}

const writersIn = new Plugin<DecorationSet>({
  key: writing,
  state: {
    init: () => DecorationSet.empty,
    apply(tr, marks) {
      const writers = tr.getMeta(writing) as readonly Writer[] | undefined;
      if (!writers) return marks.map(tr.mapping, tr.doc);
      const at = new Map<number, string[]>();
      for (const { name, paragraph = NaN } of writers) if (paragraph < tr.doc.childCount) at.set(paragraph, [...(at.get(paragraph) ?? []), name]);
      const found: Decoration[] = [];
      tr.doc.forEach((node, pos, index) => {
        const names = at.get(index);
        if (names) found.push(Decoration.node(pos, pos + node.nodeSize, { class: 'rt-writer', 'data-writer': names.join(', ') }));
      });
      return DecorationSet.create(tr.doc, found);
    },
  },
  props: { decorations: (state) => writing.getState(state) },
});

/** Hints in empty lines: what to write in an empty document, and how to add a block. */
const hints = (first: () => string) =>
  new Plugin({
    props: {
      decorations(state) {
        const { doc, selection } = state;
        const hint = (pos: number, size: number, text: string) =>
          DecorationSet.create(doc, [Decoration.node(pos, pos + size, { class: 'rt-hint', 'data-placeholder': text })]);
        const only = doc.firstChild;
        if (doc.childCount === 1 && only?.type === schema.nodes.paragraph && !only.content.size) return hint(0, only.nodeSize, first());
        const { $from, empty } = selection;
        const line = $from.parent;
        if (!empty || !$from.depth || line.content.size) return null;
        if (line.type === schema.nodes.heading) return hint($from.before(), 2, t('richtext.view.heading'));
        return line.type === schema.nodes.paragraph && ($from.depth === 1 || $from.node(-1).type === schema.nodes.details) ? hint($from.before(), 2, t('richtext.view.write_or_type_to_add')) : null;
      },
    },
  });

export type ViewOptions = {
  value: string;
  /** Write in this element, which is on a page already, instead of a new one. */
  mount?: HTMLElement;
  /** False when whoever shows the text undoes changes to it. */
  history?: boolean;
  uploads: Uploads | null;
  slashId: string;
  blocks: () => Block[];
  placeholder: () => string;
  readOnly: () => boolean;
  attributes: (state: EditorState) => Record<string, string>;
  replace: ((pos: number) => void) | null;
  /** Draw an embed as the page around the text does. */
  frame?: (url: string) => HTMLElement | null;
  tell: (message: string) => void;
  /** Shortcuts that belong to what is around the text. */
  onKey: (event: KeyboardEvent) => boolean;
  /** After every change of the text or the selection. `written` says that the text itself is another one. */
  onUpdate: (view: EditorView, tr: Transaction, written: boolean) => void;
};

export function createView(options: ViewOptions): EditorView {
  let leaving = false;
  const { uploads, readOnly } = options;
  const surroundings = new Plugin({
    props: {
      handleDOMEvents: {
        // Tab works on lists, tables and code. Escape and then Tab leaves the text.
        keydown(_, event) {
          const leave = leaving && event.key === 'Tab';
          if (event.key !== 'Shift') leaving = event.key === 'Escape';
          return leave;
        },
        // A click below the last block starts a line there.
        mousedown(view, event) {
          const last = view.state.doc.lastChild;
          const end = view.dom.lastElementChild?.getBoundingClientRect().bottom ?? 0;
          if (readOnly() || event.target !== view.dom || event.clientY <= end || last?.type === schema.nodes.paragraph) return false;
          const tr = view.state.tr.insert(view.state.doc.content.size, schema.nodes.paragraph.create());
          view.dispatch(tr.setSelection(TextSelection.atEnd(tr.doc)));
          event.preventDefault();
          view.focus();
          return true;
        },
      },
      handleKeyDown: (_, event) => options.onKey(event),
      // The caption is the only text in there, so a click would go to it.
      handleClickOn(view, _pos, node, at, event) {
        const on = event.target instanceof Element && event.target.closest('.rt-media, button');
        if (!on || !on.matches('.rt-media') || !isFigure(node)) return false;
        view.dispatch(view.state.tr.setSelection(NodeSelection.create(view.state.doc, at)));
        return true;
      },
    },
  });

  const view: EditorView = new EditorView(options.mount ? { mount: options.mount } : null, {
    state: EditorState.create({
      doc: parse(options.value),
      plugins: [
        surroundings,
        slashMenu(options.slashId, options.blocks),
        typing,
        keymap(keys),
        clipboard({ uploads, tell: options.tell }),
        ...(uploads ? [uploads.plugin()] : []),
        ...(options.history === false ? [] : [history()]),
        dropCursor({ color: false, class: 'rt-drop' }),
        gapCursor(),
        tableEditing(),
        finder,
        holder,
        writersIn,
        hints(options.placeholder),
      ],
    }),
    editable: () => !readOnly(),
    handleScrollToSelection: clearOfBars,
    attributes: (state) => ({ class: 'rt-text gesso-rich', ...options.attributes(state) }),
    nodeViews: nodeViews({ uploads, readOnly, replace: options.replace, frame: options.frame }),
    dispatchTransaction(tr) {
      const before = view.state.doc;
      view.updateState(view.state.apply(tr));
      // A plugin can change the text after a transaction that did not, as when an upload finishes.
      options.onUpdate(view, tr, view.state.doc !== before);
    },
  });
  return view;
}

/**
 * Bars that stay on top of the window would cover the caret, which the browser counts as visible.
 * `scroll-padding-top` of the page says how much they take.
 */
function clearOfBars(view: EditorView): boolean {
  const taken = parseFloat(getComputedStyle(document.documentElement).scrollPaddingTop);
  const sheet = view.dom.parentElement;
  // A field that scrolls by itself, or fills the window, is not under them.
  if (!taken || !sheet || sheet.scrollHeight > sheet.clientHeight + 1 || view.dom.closest('.rt--full')) return false;
  const { top } = view.coordsAtPos(view.state.selection.head);
  if (top < taken) scrollBy(0, top - taken);
  return false;
}

/** Longest table for finding what two texts have in common: a thousand paragraphs that all differ. */
const MAX_CELLS = 1_000_000;

/** Whether two blocks say the same, apart from spaces at the end of a line. The server stores none. */
function alike(a: Node, b: Node): boolean {
  if (!a.sameMarkup(b)) return false;
  if (!a.isTextblock) return a.childCount === b.childCount && a.children.every((child, i) => alike(child, b.child(i)));
  const bare = ({ content, lastChild }: Node) => {
    const text = lastChild?.text ?? '';
    return content.cut(0, content.size - text.length + text.trimEnd().length);
  };
  return bare(a).eq(bare(b));
}

/**
 * Which children of `a` became which of `b`: `[from, to, from, to]`, in order. In the one at `cursor` somebody
 * may have typed a space and not yet the next word.
 */
function changed(a: Node, b: Node, cursor: number): [number, number, number, number][] {
  const equal = (i: number, j: number) => a.child(i).eq(b.child(j)) || (i === cursor && alike(a.child(i), b.child(j)));
  let head = 0;
  while (head < a.childCount && head < b.childCount && equal(head, head)) head++;
  let [m, n] = [a.childCount, b.childCount];
  while (m > head && n > head && equal(m - 1, n - 1)) [m, n] = [m - 1, n - 1];
  if (m === head && n === head) return [];
  const [rows, wide] = [m - head, n - head + 1];
  if (m === head || n === head || rows * wide > MAX_CELLS) return [[head, m, head, n]];
  const same = (i: number, j: number) => equal(head + i, head + j);
  const best = new Uint32Array((rows + 1) * wide);
  for (let i = rows - 1; i >= 0; i--) {
    for (let j = wide - 2; j >= 0; j--) best[i * wide + j] = same(i, j) ? best[(i + 1) * wide + j + 1]! + 1 : Math.max(best[(i + 1) * wide + j]!, best[i * wide + j + 1]!);
  }
  const out: [number, number, number, number][] = [];
  let [i, j] = [0, 0];
  while (i < rows || j < wide - 1) {
    if (i < rows && j < wide - 1 && same(i, j)) {
      [i, j] = [i + 1, j + 1];
      continue;
    }
    const [from, to] = [i, j];
    while (i < rows || j < wide - 1) {
      if (i < rows && j < wide - 1 && same(i, j)) break;
      if (i < rows && (j === wide - 1 || best[(i + 1) * wide + j]! >= best[i * wide + j + 1]!)) i++;
      else j++;
    }
    out.push([head + from, head + i, head + to, head + j]);
  }
  return out;
}

/**
 * Show a value that came from outside, changing only the paragraphs that differ, so that the cursor stays
 * where it is in another one. Undo passes over it.
 */
export function showValue(view: EditorView, html: string) {
  const next = parse(html);
  const { doc, tr, selection } = view.state;
  const starts: number[] = [];
  doc.forEach((_, pos) => starts.push(pos));
  starts.push(doc.content.size);
  // From the end, so that the positions before it stay right.
  for (const [from, to, first, last] of changed(doc, next, selection.$from.index(0)).reverse()) {
    const pairs = to - from === last - first;
    for (let n = pairs ? to - from - 1 : 0; n >= 0; n--) {
      const [a, b] = [pairs ? doc.child(from + n) : undefined, pairs ? next.child(first + n) : undefined];
      const start = a && b && a.isTextblock && a.sameMarkup(b) ? a.content.findDiffStart(b.content) : null;
      if (!a || !b || start === null) {
        const nodes: Node[] = [];
        for (let k = pairs ? first + n : first; k < (pairs ? first + n + 1 : last); k++) nodes.push(next.child(k));
        tr.replaceWith(starts[pairs ? from + n : from]!, starts[pairs ? from + n + 1 : to]!, nodes);
        continue;
      }
      let { a: end, b: endNext } = a.content.findDiffEnd(b.content)!;
      const overlap = start - Math.min(end, endNext);
      if (overlap > 0) [end, endNext] = [end + overlap, endNext + overlap];
      const at = starts[from + n]! + 1;
      tr.replace(at + start, at + end, b.slice(start, endNext));
    }
  }
  if (tr.docChanged) view.dispatch(tr.setMeta('addToHistory', false).setMeta('fromOutside', true));
}

/** Put a text in the place of the selection, or of everything. It is one step for undo. */
export function putIn(view: EditorView, html: string, here = false) {
  const { doc, selection, tr } = view.state;
  const next = parse(html).content;
  if (here) tr.replaceRange(selection.from, selection.to, Slice.maxOpen(next));
  else tr.replaceWith(0, doc.content.size, next);
  view.dispatch(closeHistory(tr).scrollIntoView());
}

/** Type a text at the cursor key by key, so that the shortcuts for headings and lists work as if somebody did. */
export function retype(view: EditorView, text: string) {
  for (const char of text) {
    if (char === '\n') {
      const enter = new KeyboardEvent('keydown', { key: 'Enter' });
      view.someProp('handleKeyDown', (f) => f(view, enter));
      continue;
    }
    const { from, to } = view.state.selection;
    const insert = () => view.state.tr.insertText(char, from, to);
    if (!view.someProp('handleTextInput', (f) => f(view, from, to, char, insert))) view.dispatch(insert());
  }
}
