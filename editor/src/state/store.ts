import { applyPatch, findNode } from './patch';
import type { Node, NodeId, Page, Patch } from './types';

export interface DocState {
  page: Page | null;
  selection: NodeId | null;
}

export interface DocStore {
  getState(): DocState;
  subscribe(fn: () => void): () => void;
  load(page: Page): void;
  select(id: NodeId | null): void;
  /** The single entry point for edits. Later issues wrap it for undo and AI proposals. */
  apply(patch: Patch): void;
}

export function createStore(): DocStore {
  let state: DocState = { page: null, selection: null };
  const listeners = new Set<() => void>();
  const set = (next: DocState) => {
    state = next;
    listeners.forEach((l) => l());
  };
  return {
    getState: () => state,
    subscribe(fn) {
      listeners.add(fn);
      return () => listeners.delete(fn);
    },
    load: (page) => set({ page, selection: null }),
    select(id) {
      if (id !== null && !(state.page && findNode(state.page.root, id))) return;
      set({ ...state, selection: id });
    },
    apply(patch) {
      if (!state.page) throw new Error('no page loaded');
      const root: Node = applyPatch(state.page.root, patch);
      const selection = state.selection && findNode(root, state.selection) ? state.selection : null;
      set({ page: { ...state.page, root }, selection });
    },
  };
}

export const store = createStore();
