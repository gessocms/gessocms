import { edited } from './standing';
import { applyPatch, findNode } from './patch';
import {
  invertPatch,
  patchTo,
  pushHistory,
  readHistory,
  stillFits,
  treeStamp,
  trimHistory,
  writeHistory,
  type ChangePair,
  type HistoryStore,
} from './history';
import { canEdit } from './role';
import { createDoc, type DocStore } from './store';
import type { Node, NodeId, Page, Patch } from './types';
import { t } from '../words';

export interface EditOptions {
  /** Refuse edits unless the signed-in role may write. */
  guarded?: boolean;
  history?: HistoryStore | null;
  /** Called with every edit, undo and redo of a page that has a server. */
  save?: (patch: Patch) => void;
  /** Undo, or do again, what the server did in one change. Runs `otherwise` when it cannot. */
  takeBack?: (change: string, redo: boolean, otherwise: () => void) => void;
  /** Called on load. May return the page with edits that are not saved yet. */
  open?: (page: Page) => Page;
  /** Edits with the same token are one undo step: a drag, a colour pick, one go at typing on the canvas. */
  gesture?: (patch: Patch) => string | undefined;
  /** Runs the write of undo history. A drag changes the page far more often than it needs saving. */
  later?: (write: () => void) => void;
}

export function sessionStore(): HistoryStore | null {
  try {
    return globalThis.sessionStorage ?? null;
  } catch {
    return null;
  }
}

export function enableEditing(doc: DocStore, options: EditOptions = {}): DocStore {
  const { guarded = false, history = null, later = (write) => write() } = options;
  let undo: ChangePair[] = [];
  let redo: ChangePair[] = [];
  const locked = () => guarded && !canEdit();
  const remember = (page = doc.getState().page) => {
    if (page) writeHistory(history, page.id, treeStamp(page.root), undo, redo);
  };
  const show = (page: Page, selection: NodeId | null) =>
    doc.set({ page, selection: selection && findNode(page.root, selection) ? selection : null });
  const applyTree = (root: Node, selection: NodeId | null) => {
    const page = { ...doc.getState().page!, root };
    if (page.standing) page.standing = edited(page.standing);
    show(page, selection);
    later(remember);
  };
  const save = (patch: Patch) => {
    if (doc.getState().page?.siteId) options.save?.(patch);
  };
  const commit = (edit: Patch, kept: boolean) => {
    if (locked()) return;
    const { page, selection, lens } = doc.getState();
    if (!page) throw new Error(t('state.edits.no_page_loaded'));
    const patch = lens && !kept ? lens.into(page.root, edit) : edit;
    if (patch.length === 0) return;
    const { inverse, next } = invertPatch(page.root, patch);
    const now = Date.now();
    undo = pushHistory(
      undo,
      {
        patch,
        inverse,
        at: now,
        since: now,
        selection,
        gesture: kept ? undefined : options.gesture?.(patch),
        // A kept proposal must stay its own step. A later keystroke must not fold into it.
        coalesce: !kept,
      },
      selection,
    );
    redo = [];
    applyTree(next, selection);
    if (!kept) save(patch);
  };
  const step = (from: ChangePair[], to: ChangePair[], side: 'inverse' | 'patch') => {
    if (locked()) return;
    const pair = from.pop();
    const { page } = doc.getState();
    if (!pair || !page) return;
    let root: Node;
    try {
      root = applyPatch(page.root, pair[side]);
    } catch {
      undo = [];
      redo = [];
      remember();
      doc.set({});
      return;
    }
    // A step that was undone is finished. The next edit starts a new one, and doing it again is an edit of ours.
    to.push({ ...pair, coalesce: false });
    applyTree(root, pair.selection);
    const { change } = pair;
    const own = () => pair[side].length && save(pair[side]);
    if (change && options.takeBack) options.takeBack(change, side === 'patch', own);
    else own();
  };
  const { load } = doc;
  return Object.assign(doc, {
    load(raw: Page) {
      const old = doc.getState().page;
      if (old && old.id !== raw.id) remember(old);
      const page = options.open?.(raw) ?? raw;
      const saved = readHistory(history, page.id, treeStamp(page.root));
      undo = saved?.undo ?? [];
      redo = saved?.redo ?? [];
      load(page);
    },
    replace(page: Page, change?: string) {
      const { page: old, selection } = doc.getState();
      redo = [];
      let [fits, undoable] = [false, false];
      try {
        const patch = patchTo(old!.root, page.root);
        const { inverse, next } = invertPatch(old!.root, patch);
        fits = treeStamp(next) === treeStamp(page.root);
        const now = Date.now();
        undoable = fits && !!(patch.length || change);
        if (undoable) undo = trimHistory([...undo, { patch, inverse, at: now, since: now, selection, coalesce: false, change }]);
      } catch {
        /* more than fits into one step */
      }
      // Older steps were made on what is no longer there.
      if (!fits) undo = [];
      show(page, selection);
      remember();
      return undoable;
    },
    refresh(page: Page) {
      undo = stillFits(page.root, undo, 'inverse');
      redo = stillFits(page.root, redo, 'patch');
      show(page, doc.getState().selection);
      remember();
    },
    apply: (patch: Patch) => commit(patch, false),
    applyKept: (patch: Patch) => commit(patch, true),
    undo: () => step(undo, redo, 'inverse'),
    redo: () => step(redo, undo, 'patch'),
    canUndo: () => undo.length > 0 && !locked(),
    canRedo: () => redo.length > 0 && !locked(),
    lastStep: () => undo.at(-1),
  });
}

export function createStore(guarded = false, history: HistoryStore | null = sessionStore()): DocStore {
  return enableEditing(createDoc(), { guarded, history });
}
