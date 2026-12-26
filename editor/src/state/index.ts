import type { Seen } from '../api/queue';
import { findNode } from './find';
import { isCssValue, isNode, isRecord } from './guards';
import { useDoc } from './hooks';
import type { applyPatch } from './patch';
import type { Permission } from './role';
import { store, type DocStore } from './store';
import type { Node, NodeId, Page } from './types';

export * from './types';
export { DEVICES, canvasWidth, type DeviceId } from './device';
export { hasValidProps, isCssValue, isNode, isRecord, MAX_STRING_LEN } from './guards';
export { can, canEdit, type Permission } from './role';
export { findNode } from './find';
export { store, type DocState, type DocStore } from './store';
// Not from patch.ts, history.ts or edits.ts: those load with assets/saves.js, and a re-export here
// would pull them into the first download. Import them from their own files.
export { useDoc } from './hooks';

/** Installed on globalThis so the lazy Design entry can apply without bundling the store. */
export interface GessoHost {
  store: DocStore;
  findNode: (root: Node, id: NodeId) => Node | undefined;
  useDoc: typeof useDoc;
  isRecord: typeof isRecord;
  isNode: typeof isNode;
  isCssValue: typeof isCssValue;
  /** Send every waiting edit now. Rejects, with a message to show, if one cannot be saved. */
  flushPersist: () => Promise<void>;
  /**
   * Run a server call that writes the open page, after every waiting edit and before any later one.
   * Pass `seen` in the request body. Update the document inside `work`, so it matches the revision in the reply.
   */
  enqueuePersist: <T>(work: (seen: Seen) => Promise<T>) => Promise<T>;
  /** Why saving stopped and needs the user, or null. Being offline is not an error. */
  saveError: () => string | null;
  /** Draft revision on screen. Undefined until the page is loaded from a server. */
  pageRevision?: () => number | undefined;
  /** Load what others (or another panel) wrote to the open page. */
  pullPage?: () => Promise<void>;
  /** The user chose to leave with unsaved edits, so do not ask again. */
  leaving?: boolean;
  /** Signed-in user id. Unsent edits on this device belong to one user. */
  user?: string;
  applyPatch: typeof applyPatch;
  /** Show another tree on the canvas, such as a proposal. Replaced by the canvas once it loads. */
  setPreview: (root: Node, marks: string[]) => void;
  clearPreview: () => void;
  replacePage: (raw: unknown) => boolean;
  permissions: Permission[];
  /** Those for pages that nobody else keeps the same. */
  all?: Permission[];
  /** Head office keeps the page that is open the same at all locations. */
  fixed?: boolean;
  /** Where somebody works whose role is for a part of the site. Not there: everywhere. */
  places?: { kind: string }[];
  /** This person has entered a key for the AI of the editor. */
  ai?: boolean;
  /** The canvas shows a suggestion that nobody has kept. Asks what goes online; `false` stops publishing. */
  undecided?: () => Promise<boolean>;
  openPage?: (id: string | null, mode?: 'push' | 'replace' | 'none') => Promise<Page | null>;
  showPage?: (page: Page, mode?: 'push' | 'replace' | 'none') => Promise<void>;
  /** `whole`: clean formatted text, to keep as it is or not at all. */
  applyTextEdit?: (id: string, text: string, whole?: boolean) => void;
  /** A change of a text, with what its telephone and mail links lead to. */
  withTarget?: typeof import('../layers/target').withTarget;
  /** Do something with a whole block, such as moving it. The canvas brings it. */
  act?: (act: import('../canvas/stage').Act) => void;
  /** Put the cursor in a block on the canvas. */
  write?: (id: string, sample?: boolean) => void;
}

declare global {
  var __gesso: GessoHost | undefined;
}

function asPage(v: unknown): Page | null {
  if (!(isRecord(v) && typeof v.id === 'string' && typeof v.name === 'string' && isNode(v.root))) return null;
  if (v.siteId !== undefined && typeof v.siteId !== 'string') return null;
  if (v.revision !== undefined && typeof v.revision !== 'number') return null;
  return v as unknown as Page;
}

globalThis.__gesso = {
  store,
  findNode,
  useDoc,
  isRecord,
  isNode,
  isCssValue,
  // Nothing can be edited before assets/saves.js replaces these.
  flushPersist: async () => {},
  enqueuePersist: (work) => work({}),
  saveError: () => null,
  applyPatch: (root) => root,
  // assets/canvas.js replaces these.
  setPreview: () => {},
  clearPreview: () => {},
  replacePage: (raw) => {
    const page = asPage(raw);
    if (!page) return false;
    store.load(page);
    return true;
  },
  permissions: [],
};
