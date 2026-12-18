import { persistPatch, resetPersist } from '../api/persist';
import { canvasWidth, type DeviceId } from './device';
import { applyPatch, findNode } from './patch';
import {
  invertPatch,
  pushHistory,
  readHistory,
  treeStamp,
  writeHistory,
  type ChangePair,
  type HistoryStore,
} from './history';
import { canEdit } from './role';
import type { Node, NodeId, Page, Patch } from './types';

function sessionStore(): HistoryStore | null {
  try {
    return globalThis.sessionStorage ?? null;
  } catch {
    return null;
  }
}

function persist(page: Page, patch: Patch): void {
  if (!page.siteId) return;
  void persistPatch(page.siteId, page.id, patch).catch(() => {});
}

export interface DocState {
  page: Page | null;
  selection: NodeId | null;
  device: DeviceId;
}

export interface DocStore {
  getState(): DocState;
  subscribe(fn: () => void): () => void;
  load(page: Page): void;
  select(id: NodeId | null): void;
  setDevice(id: DeviceId): void;
  /** Records an inverse and persists the edit. */
  apply(patch: Patch): void;
  /** Records one undo step for a change the server already stored. Does not persist or clear history. */
  applyKept(patch: Patch): void;
  undo(): void;
  redo(): void;
  canUndo(): boolean;
  canRedo(): boolean;
  /** Records publish state for `id` without touching undo or the draft tree. */
  setPublished(id: string, at: number | null): void;
}

export function createStore(guarded = false, historyStore: HistoryStore | null = sessionStore()): DocStore {
  let state: DocState = { page: null, selection: null, device: 'desktop' };
  let undo: ChangePair[] = [];
  let redo: ChangePair[] = [];
  const listeners = new Set<() => void>();
  const set = (next: DocState) => {
    state = next;
    listeners.forEach((l) => l());
  };
  const remember = (page: Page | null, nextUndo = undo, nextRedo = redo) => {
    if (!page) return;
    writeHistory(historyStore, page.id, treeStamp(page.root), nextUndo, nextRedo);
  };
  const applyTree = (root: Node, selection: NodeId | null) => {
    const nextSel = selection && findNode(root, selection) ? selection : null;
    const page = { ...state.page!, root };
    if (page.publishedAt != null) page.hasUnpublishedEdits = true;
    set({ ...state, page, selection: nextSel });
    remember(page);
  };
  const commit = (patch: Patch, persistIt: boolean) => {
    if (guarded && !canEdit()) return;
    if (!state.page) throw new Error('no page loaded');
    if (patch.length === 0) return;
    const { inverse, next } = invertPatch(state.page.root, patch);
    const now = Date.now();
    const pair: ChangePair = {
      patch,
      inverse,
      at: now,
      since: now,
      selection: state.selection,
      // A kept proposal must stay its own step. A later keystroke must not fold into it.
      coalesce: persistIt,
    };
    undo = pushHistory(undo, pair, state.selection);
    redo = [];
    const page = state.page;
    applyTree(next, state.selection);
    if (persistIt) persist(page, patch);
  };
  return {
    getState: () => state,
    subscribe(fn) {
      listeners.add(fn);
      return () => listeners.delete(fn);
    },
    load: (page) => {
      if (state.page && state.page.id !== page.id) remember(state.page);
      resetPersist();
      const saved = readHistory(historyStore, page.id, treeStamp(page.root));
      undo = saved?.undo ?? [];
      redo = saved?.redo ?? [];
      set({ ...state, page, selection: null });
    },
    select(id) {
      if (id !== null && !(state.page && findNode(state.page.root, id))) return;
      set({ ...state, selection: id });
    },
    setDevice(id) {
      if (typeof document !== 'undefined') {
        document.documentElement.style.setProperty('--canvas-width', `${canvasWidth(id)}px`);
      }
      set({ ...state, device: id });
    },
    apply(patch) {
      commit(patch, true);
    },
    applyKept(patch) {
      commit(patch, false);
    },
    undo() {
      if (guarded && !canEdit()) return;
      const pair = undo.pop();
      if (!pair || !state.page) return;
      try {
        const page = state.page;
        const root = applyPatch(page.root, pair.inverse);
        redo.push(pair);
        applyTree(root, pair.selection);
        persist(page, pair.inverse);
      } catch {
        undo = [];
        redo = [];
        remember(state.page, undo, redo);
        listeners.forEach((l) => l());
      }
    },
    redo() {
      if (guarded && !canEdit()) return;
      const pair = redo.pop();
      if (!pair || !state.page) return;
      try {
        const page = state.page;
        const root = applyPatch(page.root, pair.patch);
        undo.push(pair);
        applyTree(root, pair.selection);
        persist(page, pair.patch);
      } catch {
        undo = [];
        redo = [];
        remember(state.page, undo, redo);
        listeners.forEach((l) => l());
      }
    },
    canUndo: () => undo.length > 0 && !(guarded && !canEdit()),
    canRedo: () => redo.length > 0 && !(guarded && !canEdit()),
    setPublished(id, at) {
      if (!state.page || state.page.id !== id) return;
      set({ ...state, page: { ...state.page, publishedAt: at, hasUnpublishedEdits: false } });
    },
  };
}

export const store = createStore(true);
