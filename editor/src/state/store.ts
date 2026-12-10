import { canvasWidth, type DeviceId } from './device';
import { applyPatch, findNode } from './patch';
import type { Node, NodeId, Page, Patch } from './types';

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
  /** The single entry point for edits. Later issues wrap it for undo and AI proposals. */
  apply(patch: Patch): void;
}

export function createStore(): DocStore {
  let state: DocState = { page: null, selection: null, device: 'desktop' };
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
    load: (page) => set({ ...state, page, selection: null }),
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
      if (!state.page) throw new Error('no page loaded');
      const root: Node = applyPatch(state.page.root, patch);
      const selection = state.selection && findNode(root, state.selection) ? state.selection : null;
      set({ ...state, page: { ...state.page, root }, selection });
    },
  };
}

export const store = createStore();
