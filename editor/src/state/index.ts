import { enqueuePersist, flushPersist, saveError } from '../api/persist';
import { setCanvasPreview } from '../canvas/preview';
import { isCssValue, isNode, isRecord } from './guards';
import { useDoc } from './hooks';
import { applyPatch, findNode } from './patch';
import type { Role } from './role';
import { store, type DocStore } from './store';
import type { Node, NodeId, Page } from './types';

export * from './types';
export { DEVICES, canvasWidth, type DeviceId } from './device';
export { isStyleName } from '../canvas/css';
export { hasValidProps, isCssValue, isNode, isRecord, MAX_STRING_LEN } from './guards';
export { canEdit, isRole, type Role } from './role';
export { applyPatch, findNode, findParent, subtreeIds, validateNode } from './patch';
export { createStore, store, type DocState, type DocStore } from './store';
export {
  invertPatch,
  isDocUndoTarget,
  pushHistory,
  MAX_HISTORY,
  MAX_HISTORY_BYTES,
  COALESCE_MS,
  MAX_COALESCE_MS,
} from './history';
export { useDoc } from './hooks';

/** Installed on globalThis so the lazy Design entry can apply without bundling the store. */
export interface GessoHost {
  store: DocStore;
  findNode: (root: Node, id: NodeId) => Node | undefined;
  useDoc: typeof useDoc;
  isRecord: typeof isRecord;
  isNode: typeof isNode;
  isCssValue: typeof isCssValue;
  flushPersist: typeof flushPersist;
  enqueuePersist: typeof enqueuePersist;
  saveError: typeof saveError;
  applyPatch: typeof applyPatch;
  setPreview: (root: Node, marks: string[]) => void;
  clearPreview: () => void;
  replacePage: (raw: unknown) => boolean;
  role: Role;
  openPage?: (id: string | null, mode?: 'push' | 'replace' | 'none') => Promise<Page | null>;
  showPage?: (page: Page, mode?: 'push' | 'replace' | 'none') => void;
  applyTextEdit?: (id: string, text: string) => void;
}

declare global {
  var __gesso: GessoHost | undefined;
}

function asPage(v: unknown): Page | null {
  if (!(isRecord(v) && typeof v.id === 'string' && typeof v.name === 'string' && isNode(v.root))) return null;
  const siteId = v.siteId;
  if (siteId !== undefined && typeof siteId !== 'string') return null;
  const page: Page = { id: v.id, name: v.name, root: v.root };
  if (typeof siteId === 'string') page.siteId = siteId;
  return page;
}

globalThis.__gesso = {
  store,
  findNode,
  useDoc,
  isRecord,
  isNode,
  isCssValue,
  flushPersist,
  enqueuePersist,
  saveError,
  applyPatch,
  setPreview: (root, marks) => setCanvasPreview({ root, marks }),
  clearPreview: () => setCanvasPreview(null),
  replacePage: (raw) => {
    const page = asPage(raw);
    if (!page) return false;
    store.load(page);
    return true;
  },
  role: 'viewer',
};
