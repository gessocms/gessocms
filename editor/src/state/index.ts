import { flushPersist } from '../api/persist';
import { isCssValue, isNode, isRecord } from './guards';
import { useDoc } from './hooks';
import { findNode } from './patch';
import type { Role } from './role';
import { store, type DocStore } from './store';
import type { Node, NodeId } from './types';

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
  role: Role;
}

declare global {
  var __gesso: GessoHost | undefined;
}

globalThis.__gesso = { store, findNode, useDoc, isRecord, isNode, isCssValue, flushPersist, role: 'viewer' };
