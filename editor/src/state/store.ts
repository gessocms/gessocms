import type { Bound, Trial } from '../canvas/bound';
import type { NightNames } from '../canvas/night';
import type { Parts } from '../parts/parts';
import { canvasWidth, type DeviceId } from './device';
import { findNode } from './find';
import type { NodeId, Page, Patch, Standing, StateName } from './types';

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
  /** How the canvas shows the page while somebody works on its look. */
  shown?: Shown;
}

export interface Shown {
  /** In dark mode, with the names of the site. */
  dark?: boolean;
  names?: NightNames;
  /** The selected block looks as in this state. */
  state?: StateName;
}

export interface DocStore {
  getState(): DocState;
  subscribe(fn: () => void): () => void;
  /** Merge into the state and notify. Edits go through `apply`, not here. */
  set(next: Partial<DocState>): void;
  /** Open a page, or put a different document in its place. */
  load(page: Page): void;
  /**
   * Show what the server put in place of the whole draft, as one step that can be undone. `change` is
   * the change it was. False when there is no such step: nothing differs, or it would be too large,
   * and then nothing can be undone any more.
   */
  replace(page: Page, change?: string): boolean;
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
  /** The step that `undo` takes back now. It is another object after every edit, undo and redo. */
  lastStep(): object | undefined;
  /** What the server says about where `id` stands. Touches neither undo nor the draft. */
  setStanding(id: string, standing: Standing): void;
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
    replace: (page) => (doc.set({ page }), false),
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
    lastStep: () => undefined,
    setStanding(id, standing) {
      if (state.page?.id !== id) return;
      doc.set({ page: { ...state.page, standing } });
    },
  };
  return doc;
}

export const store = createDoc();
