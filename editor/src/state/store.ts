import { persistPatch, resetPersist } from '../api/persist';
import { canvasWidth, type DeviceId } from './device';
import { applyPatch, findNode } from './patch';
import { invertPatch, pushHistory, type ChangePair } from './history';
import { canEdit } from './role';
import type { Node, NodeId, Page, Patch } from './types';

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
  /** The single entry point for edits. Records an inverse for undo. */
  apply(patch: Patch): void;
  undo(): void;
  redo(): void;
  canUndo(): boolean;
  canRedo(): boolean;
}

export function createStore(guarded = false): DocStore {
  let state: DocState = { page: null, selection: null, device: 'desktop' };
  let undo: ChangePair[] = [];
  let redo: ChangePair[] = [];
  const listeners = new Set<() => void>();
  const set = (next: DocState) => {
    state = next;
    listeners.forEach((l) => l());
  };
  const applyTree = (root: Node, selection: NodeId | null) => {
    const nextSel = selection && findNode(root, selection) ? selection : null;
    set({ ...state, page: { ...state.page!, root }, selection: nextSel });
  };
  return {
    getState: () => state,
    subscribe(fn) {
      listeners.add(fn);
      return () => listeners.delete(fn);
    },
    load: (page) => {
      undo = [];
      redo = [];
      resetPersist();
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
      if (guarded && !canEdit()) return;
      if (!state.page) throw new Error('no page loaded');
      if (patch.length === 0) return;
      const { inverse, next } = invertPatch(state.page.root, patch);
      const now = Date.now();
      const pair: ChangePair = { patch, inverse, at: now, since: now, selection: state.selection };
      undo = pushHistory(undo, pair, state.selection);
      redo = [];
      const page = state.page;
      applyTree(next, state.selection);
      persist(page, patch);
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
        redo = [];
        listeners.forEach((l) => l());
      }
    },
    canUndo: () => undo.length > 0 && !(guarded && !canEdit()),
    canRedo: () => redo.length > 0 && !(guarded && !canEdit()),
  };
}

export const store = createStore(true);
