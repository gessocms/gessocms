import { dropCursor } from 'prosemirror-dropcursor';
import { gapCursor } from 'prosemirror-gapcursor';
import { closeHistory, history } from 'prosemirror-history';
import { keymap } from 'prosemirror-keymap';
import { Slice } from 'prosemirror-model';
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
        return line.type === schema.nodes.paragraph && $from.depth === 1 ? hint($from.before(), 2, t('richtext.view.write_or_type_to_add')) : null;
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

/** Show a value that came from outside, changing only what differs. Undo passes over it. */
export function showValue(view: EditorView, html: string) {
  const next = parse(html);
  const { doc, tr } = view.state;
  const start = doc.content.findDiffStart(next.content);
  if (start === null) return;
  const end = doc.content.findDiffEnd(next.content);
  let { a, b } = end ?? { a: doc.content.size, b: next.content.size };
  const overlap = start - Math.min(a, b);
  if (overlap > 0) {
    a += overlap;
    b += overlap;
  }
  view.dispatch(tr.replace(start, a, next.slice(start, b)).setMeta('addToHistory', false).setMeta('fromOutside', true));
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
