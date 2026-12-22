/**
 * The save queue. An edit stays here, and in local storage, until the server
 * says it has it. Each batch has an id the server applies once, so anything
 * unclear is simply sent again.
 */
import { isRecord } from '../state/guards';
import { squash } from '../state/history';
import type { Node, Op, Page, Patch } from '../state/types';
import { csrfFromCookie } from './csrf';

/** A pause this long after the last edit sends it. */
export const PAUSE_MS = 500;
/** Steady typing is sent at least this often. */
export const STEADY_MS = 5000;
/** Longest wait for the end of a drag, in case its last event never comes. */
export const HOLD_MS = 10_000;
const TIMEOUT_MS = 20_000;
const MAX_BACKOFF_MS = 30_000;
const MAX_RETRY_AFTER_MS = 5 * 60_000;
/** Below the server's 256 ops and 64 KiB per patch. */
const MAX_BATCH_OPS = 200;
const MAX_BATCH_BYTES = 48 * 1024;
/** Browsers refuse a request that should outlive the page above 64 KiB. */
const MAX_KEEPALIVE_BYTES = 60 * 1024;

export const JOURNAL = 'gesso:q:';

/** What this editor had loaded, for the server to compare with. */
export interface Seen {
  base?: number;
  client?: string;
  batch?: string;
  accept?: number;
}

export interface Item extends Seen {
  batch: string;
  client: string;
  patch: Patch;
  at: number;
  /** It may have reached the server, so its content and id can no longer change. */
  tried?: boolean;
}

export interface Target {
  site: string;
  page: string;
  name: string;
  user: string;
}

export interface Journal extends Target {
  v: 1;
  client: string;
  at: number;
  /** The tab said it was going away. */
  closed?: boolean;
  items: Item[];
}

export interface Overlap {
  node: string;
  field: string;
  gone: boolean;
}

export interface Clash {
  revision: number;
  by: { name: string; you: boolean } | null;
  overlaps: Overlap[];
  root: Node;
}

/** Saving stopped, and only the user can say how to go on. */
export interface Problem {
  reason: 'conflict' | 'signin' | 'denied' | 'gone' | 'rejected';
  message: string;
  clash?: Clash;
}

export type Status =
  | { kind: 'saved' | 'saving' }
  | { kind: 'waiting'; offline: boolean }
  | { kind: 'stopped'; problem: Problem };

type Outcome =
  | { kind: 'ok'; body: Record<string, unknown> }
  | { kind: 'again'; offline: boolean; after: number }
  | { kind: 'stop'; problem: Problem };

export type JournalStore = Pick<Storage, 'getItem' | 'setItem' | 'removeItem'>;

export interface Env {
  storage: JournalStore | null;
  /** The status or the waiting edits changed. */
  changed(): void;
  /** Every edit is saved, but the draft also holds edits by others. */
  behind(): void;
}

export function newId(): string {
  return crypto.randomUUID().replaceAll('-', '');
}

export function changesUrl(t: Target): string {
  return `/api/editor/sites/${encodeURIComponent(t.site)}/pages/${encodeURIComponent(t.page)}/changes`;
}

export function saveHeaders(): Record<string, string> {
  const cookie = typeof document === 'undefined' ? '' : document.cookie;
  return { 'content-type': 'application/json', 'x-csrf-token': csrfFromCookie(cookie) };
}

/** The block an op changes. */
export function nodeOf(op: Op): string {
  return op.op === 'insert' ? op.node.id : op.id;
}

function subtree(node: Node): string[] {
  return [node.id, ...node.children.flatMap(subtree)];
}

/** The server's name for what an op changes. Same rules as `gesso_core::merge::field_of`. */
export function fieldOf(op: Op): string {
  switch (op.op) {
    case 'set':
    case 'unset':
      return ['text', 'label', 'rich'].includes(op.prop) ? 'text' : op.prop;
    case 'set_style':
    case 'unset_style':
      return 'style.' + op.prop;
    case 'set_content':
      return 'text';
    case 'set_binding':
      return 'binding';
    default:
      return 'block';
  }
}

function bytes(text: string): number {
  return new TextEncoder().encode(text).length;
}

function fits(patch: Patch): boolean {
  return patch.length <= MAX_BATCH_OPS && bytes(JSON.stringify(patch)) <= MAX_BATCH_BYTES;
}

/** Cut a patch the server would refuse for its size, such as putting back a very large section. */
export function split(patch: Patch): Patch[] {
  if (fits(patch)) return [patch];
  const out: Patch[] = [];
  let cur: Patch = [];
  const add = (op: Op) => {
    if (cur.length && !fits([...cur, op])) {
      out.push(cur);
      cur = [];
    }
    if (op.op !== 'insert' || !op.node.children.length || fits([op])) {
      cur.push(op);
      return;
    }
    const { node } = op;
    add({ ...op, node: { ...node, children: [] } });
    node.children.forEach((child, index) => add({ op: 'insert', parent: node.id, index, node: child }));
  };
  patch.forEach(add);
  if (cur.length) out.push(cur);
  return out;
}

function retryAfter(res: Response): number {
  const raw = res.headers.get('retry-after');
  if (!raw) return 0;
  const seconds = Number(raw);
  const ms = Number.isFinite(seconds) ? seconds * 1000 : Date.parse(raw) - Date.now();
  return Math.min(Math.max(ms || 0, 0), MAX_RETRY_AFTER_MS);
}

function readClash(body: Record<string, unknown>): Clash | null {
  const { revision, page, overlaps, by } = body;
  if (body.error !== 'conflict' || typeof revision !== 'number' || !isRecord(page) || !Array.isArray(overlaps)) return null;
  return {
    revision,
    by: isRecord(by) && typeof by.name === 'string' ? { name: by.name, you: by.you === true } : null,
    overlaps: overlaps.filter(
      (o): o is Overlap => isRecord(o) && typeof o.node === 'string' && typeof o.field === 'string',
    ),
    root: page.root as Node,
  };
}

async function readOutcome(res: Response): Promise<Outcome> {
  const body: unknown = await res.json().catch(() => null);
  const { status } = res;
  // A proxy or a sign-in page can answer 200 without the edit having been saved.
  if (res.ok && isRecord(body) && typeof body.revision === 'number') return { kind: 'ok', body };
  if (res.ok || status === 408 || status === 425 || status === 429 || status >= 500) {
    return { kind: 'again', offline: false, after: retryAfter(res) };
  }
  // Some answers only repeat their code, as in `{error: "validation", message: "validation"}`.
  const said = isRecord(body) && typeof body.message === 'string' && body.message !== body.error ? body.message : '';
  const stop = (reason: Problem['reason'], message: string, clash?: Clash): Outcome => ({
    kind: 'stop',
    problem: { reason, message, clash },
  });
  if (status === 401) return stop('signin', 'You’re signed out. Sign in again to save your edits.');
  if (status === 403) return stop('denied', 'You don’t have permission to edit this page.');
  if (status === 404 || status === 410) return stop('gone', 'This page was deleted.');
  const clash = status === 409 && isRecord(body) ? readClash(body) : null;
  if (clash) return stop('conflict', said || 'Someone else changed this page.', clash);
  return stop('rejected', said ? `The server refused this edit: ${said}` : 'The server refused this edit.');
}

export class SaveQueue {
  client: string;
  /** Draft revision the document on screen includes. */
  base?: number;
  problem?: Problem;
  /** Goes up with every edit and reply, to notice that something happened during a request. */
  ticks = 0;
  private items: Item[];
  private busy = false;
  private hold = false;
  private closed = false;
  private behind = false;
  private accept?: number;
  private editedAt = 0;
  private pause = PAUSE_MS;
  private tries = 0;
  private retryAt = 0;
  private offline = false;
  private timer?: ReturnType<typeof setTimeout>;
  private waiters: { resolve(): void; reject(e: Error): void }[] = [];

  constructor(
    readonly target: Target,
    private env: Env,
    left?: { client: string; items: Item[] },
  ) {
    this.client = left?.client ?? newId();
    // A tab that crashed may have sent these. The ids make a second try safe, a changed batch would not be.
    this.items = (left?.items ?? []).map((item) => ({ ...item, tried: true }));
    if (left) this.write();
  }

  get waiting(): readonly Item[] {
    return this.items;
  }

  get idle(): boolean {
    return !this.items.length && !this.busy;
  }

  get status(): Status {
    if (this.problem) return { kind: 'stopped', problem: this.problem };
    if (this.retryAt && this.items.length) return { kind: 'waiting', offline: this.offline };
    return { kind: this.idle ? 'saved' : 'saving' };
  }

  push(patch: Patch, pause = PAUSE_MS): void {
    const last = this.items.at(-1);
    const open = last && !last.tried && last.base === this.base && last.accept === this.accept;
    const merged = open ? squash([...last.patch, ...patch]) : null;
    if (last && merged && fits(merged)) last.patch = merged;
    else {
      for (const part of split(squash(patch))) {
        this.items.push({ ...this.seen(), batch: newId(), client: this.client, patch: part, at: Date.now() });
      }
    }
    this.editedAt = Date.now();
    this.pause = pause;
    this.moved();
    this.plan();
  }

  /** While a drag is going on, keep its edits together and send them at the end. */
  gesture(active: boolean): void {
    if (this.hold === active) return;
    this.hold = active;
    if (!active) this.pause = 0;
    this.plan();
  }

  /** Send now. Resolves when the server has every edit, rejects with a message to show if it does not get one. */
  flush(): Promise<void> {
    if (this.idle) return Promise.resolve();
    if (this.problem) return Promise.reject(new Error(this.problem.message));
    return new Promise((resolve, reject) => {
      this.waiters.push({ resolve, reject });
      void this.pump();
    });
  }

  /** See `enqueuePersist` in state/index.ts. */
  async run<T>(work: (seen: Seen) => Promise<T>): Promise<T> {
    while (!this.idle) await this.flush();
    this.busy = true;
    this.moved();
    try {
      const reply = await work({ ...this.seen(), client: this.client, batch: newId() });
      if (isRecord(reply)) this.saved(reply);
      return reply;
    } finally {
      this.busy = false;
      this.moved();
      this.next();
    }
  }

  /** Try again at once: the connection is back, the user signed in or pressed Retry. */
  retry(): void {
    this.problem = undefined;
    this.retryAt = 0;
    this.moved();
    void this.pump();
  }

  /** Something suggests a request would work now. Unlike `retry`, never repeats an edit that was refused. */
  wake(): void {
    if (this.problem ? this.problem.reason === 'signin' : this.retryAt && this.offline) this.retry();
  }

  /** Do not send anything until the user acts or `wake` finds that it can go on. */
  stop(problem: Problem): void {
    if (this.problem) return;
    this.problem = problem;
    this.fail(problem.message);
    this.moved();
  }

  /** The document on screen is now `revision`, plus the waiting edits as far as they fit. */
  synced(revision: number | undefined): void {
    this.base = revision;
    this.behind = this.items.length > 0;
    this.accept = undefined;
  }

  /** The server has a revision that this editor did not make. */
  notice(revision: number): void {
    if (!this.idle || this.base === undefined || revision === this.base) return;
    this.behind = true;
    this.env.behind();
  }

  /** Answer to a conflict: save my edits over theirs. */
  keepMine(): void {
    this.accept = this.problem?.clash?.revision;
    for (const item of this.items) item.accept = this.accept;
    this.retry();
  }

  /** Answer to a conflict: drop my edits where the two overlap and save the rest. */
  useTheirs(): void {
    const clash = this.problem?.clash;
    if (!clash) return;
    const theirs = new Set(clash.overlaps.map((o) => (o.gone ? o.node : `${o.node} ${o.field}`)));
    this.drop(
      (op) =>
        !theirs.size ||
        theirs.has(nodeOf(op)) ||
        theirs.has(`${nodeOf(op)} ${fieldOf(op)}`) ||
        ('parent' in op && theirs.has(op.parent)),
    );
    this.accept = clash.revision;
    for (const item of this.items) item.accept = this.accept;
    this.settle();
  }

  /** Give up the refused edit. When it is the page or the account that is refused, give up all of them. */
  discard(): void {
    const all = this.problem?.reason !== 'rejected';
    const refused = new Set(this.items[0]?.patch);
    this.drop((op) => all || refused.has(op));
    this.settle();
  }

  /** The tab is going away. What the browser still sends may be lost, so the journal stays. */
  close(): void {
    this.closed = true;
    const item = this.items[0];
    if (!item) return;
    if (!this.busy && !this.problem) {
      item.tried = true;
      const body = this.body(item);
      if (bytes(body) <= MAX_KEEPALIVE_BYTES) {
        void fetch(changesUrl(this.target), { method: 'POST', headers: saveHeaders(), body, keepalive: true }).catch(
          () => {},
        );
      }
    }
    this.write();
  }

  /** The browser brought the tab back from its cache. */
  reopen(): void {
    this.closed = false;
    if (!this.items.length) return;
    this.write();
    this.wake();
    this.plan();
  }

  private seen(): Seen {
    return { base: this.base, accept: this.accept };
  }

  private body({ base, client, batch, accept, patch }: Item): string {
    return JSON.stringify({ patch, keep: true, base, client, batch, accept });
  }

  /**
   * Remove edits, and whatever was done to a block that only existed because of them.
   * A batch that shrinks is a new batch: the server never saved the old one.
   */
  private drop(unwanted: (op: Op) => boolean): void {
    const never = new Set<string>();
    this.items = this.items.flatMap((item) => {
      const patch = item.patch.filter((op) => {
        const lost = unwanted(op) || never.has(nodeOf(op)) || ('parent' in op && never.has(op.parent));
        if (lost && op.op === 'insert') subtree(op.node).forEach((id) => never.add(id));
        return !lost;
      });
      if (patch.length === item.patch.length) return [item];
      return patch.length ? [{ ...item, patch, batch: newId() }] : [];
    });
    // The document still shows what was dropped.
    this.behind = true;
  }

  private settle(): void {
    this.problem = undefined;
    this.retryAt = 0;
    this.moved();
    if (this.items.length) void this.pump();
    else this.next();
  }

  private plan(): void {
    if (this.problem || this.busy || !this.items.length) return;
    clearTimeout(this.timer);
    const { at, tried } = this.items[0];
    const quiet = Math.min(this.editedAt + this.pause, at + STEADY_MS);
    const due = tried ? 0 : this.hold ? this.editedAt + HOLD_MS : quiet;
    this.timer = setTimeout(() => void this.pump(), Math.max(0, Math.max(due, this.retryAt) - Date.now()));
  }

  private async pump(): Promise<void> {
    if (this.busy || this.problem) return;
    const item = this.items[0];
    if (!item) return this.next();
    clearTimeout(this.timer);
    item.tried = true;
    this.busy = true;
    this.moved();
    const outcome = await this.send(item);
    this.busy = false;
    if (outcome.kind === 'ok') {
      this.items.shift();
      this.tries = 0;
      this.retryAt = 0;
      this.saved(outcome.body);
    } else if (outcome.kind === 'again') {
      this.offline = outcome.offline;
      const backoff = Math.min(1000 * 2 ** this.tries++, MAX_BACKOFF_MS) * (0.75 + Math.random() / 2);
      this.retryAt = Date.now() + Math.max(backoff, outcome.after);
      this.fail('Your edits aren’t saved yet. They’re kept on this device and will be sent again.');
    } else if (outcome.problem.reason === 'rejected' && item.patch.length > 1) {
      // Close in on the edit that is refused, so the others in the batch are still saved.
      const half = item.patch.length >> 1;
      const parts = [item.patch.slice(0, half), item.patch.slice(half)];
      this.items.splice(0, 1, ...parts.map((patch) => ({ ...item, patch, batch: newId() })));
    } else {
      this.problem = outcome.problem;
      this.fail(outcome.problem.message);
    }
    this.moved();
    this.next();
  }

  private async send(item: Item): Promise<Outcome> {
    const body = this.body(item);
    try {
      const res = await fetch(changesUrl(this.target), {
        method: 'POST',
        headers: saveHeaders(),
        body,
        keepalive: bytes(body) <= MAX_KEEPALIVE_BYTES,
        signal: AbortSignal.timeout(TIMEOUT_MS),
      });
      return await readOutcome(res);
    } catch {
      return { kind: 'again', offline: true, after: 0 };
    }
  }

  private saved(reply: Record<string, unknown>): void {
    if (typeof reply.revision !== 'number') return;
    if (reply.behind === true) this.behind = true;
    // While others' edits are missing here, the document is still based on the older revision.
    else if (!this.behind) this.base = reply.revision;
  }

  private next(): void {
    if (this.items.length) {
      if (this.waiters.length && !this.problem) void this.pump();
      else this.plan();
      return;
    }
    if (this.busy) return;
    this.waiters.splice(0).forEach((w) => w.resolve());
    if (this.behind) this.env.behind();
  }

  private fail(message: string): void {
    this.waiters.splice(0).forEach((w) => w.reject(new Error(message)));
  }

  private moved(): void {
    this.ticks++;
    this.write();
    this.env.changed();
  }

  private write(): void {
    const { storage } = this.env;
    const key = JOURNAL + this.target.page + ':' + this.client;
    try {
      if (!this.items.length) storage?.removeItem(key);
      else {
        const { items, client, closed, target } = this;
        const journal: Journal = { v: 1, ...target, client, at: Date.now(), closed, items };
        storage?.setItem(key, JSON.stringify(journal));
      }
    } catch {
      // Storage is full or blocked. The edits stay in memory and leaving the page asks first.
    }
  }
}

/** The unsent edits another tab left behind, oldest first. */
export function readJournals(storage: Storage | null, user: string): Journal[] {
  const found: Journal[] = [];
  for (let i = 0; storage && i < storage.length; i++) {
    const key = storage.key(i);
    if (!key?.startsWith(JOURNAL)) continue;
    try {
      const journal: unknown = JSON.parse(storage.getItem(key) ?? '');
      if (isRecord(journal) && journal.v === 1 && journal.user === user && Array.isArray(journal.items)) {
        found.push(journal as unknown as Journal);
      }
    } catch {
      /* not ours */
    }
  }
  return found.sort((a, b) => a.at - b.at);
}

/** `root` with the waiting edits on top. An edit that no longer fits is left out; the server decides about it. */
export function overlay(page: Page, items: readonly Item[], apply: (root: Node, patch: Patch) => Node): Page {
  let { root } = page;
  for (const { patch } of items) {
    try {
      root = apply(root, patch);
    } catch {
      /* see above */
    }
  }
  return root === page.root ? page : { ...page, root, hasUnpublishedEdits: page.publishedAt != null };
}
