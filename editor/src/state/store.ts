import type { Bound, Trial } from '../canvas/bound';
import type { Parts } from '../parts/parts';
import { canvasWidth, type DeviceId } from './device';
import { findNode } from './find';
import type { NodeId, Page, Patch } from './types';

export interface DocState {
  page: Page | null;
  selection: NodeId | null;
  device: DeviceId;
  /** What the bindings of the page show. The canvas asks for it when they change. */
  bound?: Bound | null;
  /** The shared parts of the site, with the blocks of those on the page. The canvas reads them. */
  parts?: Parts;
  /** The item and values an item template is tried with. */
  trial?: Trial;
}

export interface DocStore {
  getState(): DocState;
  subscribe(fn: () => void): () => void;
  /** Merge into the state and notify. Edits go through `apply`, not here. */
  set(next: Partial<DocState>): void;
  /** Open a page, or put a different document in its place. */
  load(page: Page): void;
  /** Show edits others made to the open page. Keeps the selection and every undo step that still fits. */
  refresh(page: Page): void;
  select(id: NodeId | null): void;
  setDevice(id: DeviceId): void;
  /** Records an inverse and queues the edit to be saved. */
  apply(patch: Patch): void;
  /** Records one undo step for a change the server already stored. Does not save it or clear history. */
  applyKept(patch: Patch): void;
  undo(): void;
  redo(): void;
  canUndo(): boolean;
  canRedo(): boolean;
  /** Records publish state for `id` without touching undo or the draft tree. */
  setPublished(id: string, at: number | null): void;
}

const off = () => {};
const no = () => false;

/** The document as the shell needs it to paint. assets/saves.js adds editing (see edits.ts). */
export function createDoc(): DocStore {
  let state: DocState = { page: null, selection: null, device: 'desktop' };
  const listeners = new Set<() => void>();
  const doc: DocStore = {
    getState: () => state,
    subscribe(fn) {
      listeners.add(fn);
      return () => listeners.delete(fn);
    },
    set(next) {
      state = { ...state, ...next };
      listeners.forEach((l) => l());
    },
    load: (page) => doc.set({ page, selection: null }),
    refresh: (page) => doc.set({ page }),
    select(id) {
      if (id !== null && !(state.page && findNode(state.page.root, id))) return;
      doc.set({ selection: id });
    },
    setDevice(id) {
      if (typeof document !== 'undefined') {
        document.documentElement.style.setProperty('--canvas-width', `${canvasWidth(id)}px`);
      }
      doc.set({ device: id });
    },
    apply: off,
    applyKept: off,
    undo: off,
    redo: off,
    canUndo: no,
    canRedo: no,
    setPublished(id, at) {
      if (state.page?.id !== id) return;
      doc.set({ page: { ...state.page, publishedAt: at, hasUnpublishedEdits: false } });
    },
  };
  return doc;
}

export const store = createDoc();
