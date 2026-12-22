import { Plugin, PluginKey, type EditorState } from 'prosemirror-state';
import type { EditorView } from 'prosemirror-view';
import { schema } from './schema';

/** One thing that can be added to the text. */
export type Block = {
  id: string;
  title: string;
  hint: string;
  words: string;
  icon: string;
  run: (view: EditorView) => void;
};

type Open = { from: number; query: string; at: number };

const key = new PluginKey<Open | null>('slash');

export const slash = (state: EditorState): Open | null => key.getState(state) ?? null;

export function search(blocks: Block[], query: string): Block[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  const text = (b: Block) => `${b.title} ${b.words}`.toLowerCase();
  const hits = blocks.filter((b) => words.every((w) => text(b).split(/\s+/).some((t) => t.startsWith(w))));
  const first = (b: Block) => (b.title.toLowerCase().startsWith(words[0] ?? '') ? 0 : 1);
  return hits.sort((a, b) => first(a) - first(b));
}

/** What was typed after a slash that starts a word, up to the cursor. */
function typed(state: EditorState): Omit<Open, 'at'> | null {
  const { $from, empty } = state.selection;
  if (!empty || !$from.parent.isTextblock || $from.parent.type.spec.code) return null;
  if (schema.marks.code.isInSet($from.marks())) return null;
  const before = $from.parent.textBetween(Math.max(0, $from.parentOffset - 40), $from.parentOffset, undefined, '\ufffc');
  const hit = /(?:^|\s)\/([\p{L}\d][\p{L}\d -]*)?$/u.exec(before);
  const query = hit?.[1] ?? '';
  return hit ? { from: $from.pos - query.length - 1, query } : null;
}

export function slashMenu(id: string, blocks: () => Block[]): Plugin {
  const close = (view: EditorView) => view.dispatch(view.state.tr.setMeta(key, null));
  return new Plugin<Open | null>({
    key,
    state: {
      init: () => null,
      apply(tr, open, _, state) {
        const meta = tr.getMeta(key) as { at: number } | null | undefined;
        if (meta === null) return null;
        if (meta && open) return { ...open, at: meta.at };
        if (!tr.docChanged && !tr.selectionSet) return open;
        const next = typed(state);
        // Only typing the slash opens the menu, not moving to one.
        if (!next || (!open && (next.query || !tr.docChanged || tr.getMeta('addToHistory') === false || tr.getMeta('paste')))) return null;
        if (open && open.query !== next.query && !search(blocks(), next.query).length && /\s/.test(next.query)) return null;
        return { ...next, at: open?.query === next.query ? open.at : 0 };
      },
    },
    props: {
      attributes: (state): Record<string, string> => {
        const open = slash(state);
        const hits = open ? search(blocks(), open.query) : [];
        return open && hits.length
          ? { 'aria-controls': id, 'aria-activedescendant': `${id}-${hits[open.at]?.id}`, 'aria-haspopup': 'listbox' }
          : {};
      },
      handleKeyDown(view, event) {
        const open = slash(view.state);
        if (!open || event.isComposing) return false;
        if (event.key === 'Escape') {
          close(view);
          return true;
        }
        const hits = search(blocks(), open.query);
        if (!hits.length) return false;
        const by = { ArrowDown: 1, ArrowUp: -1 }[event.key];
        if (by) {
          view.dispatch(view.state.tr.setMeta(key, { at: (open.at + by + hits.length) % hits.length }));
          return true;
        }
        if (event.key === 'Enter' || event.key === 'Tab') {
          choose(view, hits[open.at]);
          return true;
        }
        return false;
      },
      handleDOMEvents: {
        blur: (view) => {
          if (slash(view.state)) close(view);
          return false;
        },
      },
    },
  });
}

/** Take the typed command out of the text and run it. */
export function choose(view: EditorView, block: Block) {
  const open = slash(view.state);
  const tr = view.state.tr.setMeta(key, null);
  if (open) tr.delete(open.from, open.from + open.query.length + 1);
  view.dispatch(tr);
  view.focus();
  block.run(view);
}
