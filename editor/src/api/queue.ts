/**
 * The save queue. An edit stays here, and in local storage, until the server
 * says it has it. Each batch has an id the server applies once, so anything
 * unclear is simply sent again. What an edit looks like and where it goes is up
 * to the `Wire`: see persist.ts for pages, collections/wire.ts for items.
 */
import { isRecord } from '../state/guards';
import { csrfFromCookie } from './csrf';
import { ARRIVED } from '../ui/arrived';
import { t } from '../words';

/** A pause this long after the last edit sends it. */
export const PAUSE_MS = 500;
/** Steady typing is sent at least this often. */
export const STEADY_MS = 5000;
/** Longest wait for the end of a drag, in case its last event never comes. */
export const HOLD_MS = 10_000;
const TIMEOUT_MS = 20_000;
const MAX_BACKOFF_MS = 30_000;
const MAX_RETRY_AFTER_MS = 5 * 60_000;
/** Browsers refuse a request that should outlive the page above 64 KiB. */
const MAX_KEEPALIVE_BYTES = 60 * 1024;

/** What this editor had loaded, for the server to compare with. */
export interface Seen {
  base?: number;
  client?: string;
  batch?: string;
  accept?: number;
  /** The author gave this up in favour of what others wrote until then. It only goes into the history. */
  yields?: number;
  /** Whose edit it is. The server refuses it when somebody else is signed in by now. */
  user?: string;
}

export interface Batch<O> extends Seen {
  batch: string;
  client: string;
  patch: O[];
  at: number;
  /** It may have reached the server, so its content and id can no longer change. */
  tried?: boolean;
}

export interface Target {
  site: string;
  /** Id of the page or item. */
  page: string;
  name: string;
  user: string;
}

export type Journal<O, T extends Target = Target> = T & {
  v: 1;
  client: string;
  at: number;
  /** The tab said it was going away. */
  closed?: boolean;
  items: Batch<O>[];
};

export interface Overlap {
  node: string;
  field: string;
  gone: boolean;
}

/** Of a text that two people changed: the paragraphs that both changed. */
export interface Meeting {
  node: string;
  field: string;
  places: { ours: string; theirs: string }[];
}

export interface Clash<D> {
  revision: number;
  by: { name: string; you: boolean } | null;
  overlaps: Overlap[];
  meetings: Meeting[];
  /** The document as it is on the server. */
  theirs: D;
}

/** Saving stopped, and only the user can say how to go on. */
export interface Problem<D = never> {
  reason: 'conflict' | 'signin' | 'denied' | 'gone' | 'rejected' | 'full';
  message: string;
  /** This was the demo, and it is over: nobody signs in again. */
  over?: boolean;
  /** The input that the server refused. */
  field?: string;
  clash?: Clash<D>;
}

/** The answer to somebody without a session. Where it ends for everybody at once, the server says so. */
export const signedOut = (body: unknown, message: string): Problem =>
  isRecord(body) && body.error === 'demo_over' && typeof body.message === 'string'
    ? { reason: 'signin', message: body.message, over: true }
    : { reason: 'signin', message };

export type Status<D = unknown> =
  /** `loading`: edits were given up, and the screen still shows them. */
  | { kind: 'saved' | 'saving' | 'loading' }
  /** `why` when the server has no room, which can take long. */
  | { kind: 'waiting'; offline: boolean; why?: string }
  | { kind: 'stopped'; problem: Problem<D> };

type Outcome<D> =
  | { kind: 'ok'; body: Record<string, unknown> }
  | { kind: 'again'; offline: boolean; after: number; why?: string }
  | { kind: 'stop'; problem: Problem<D> };

export type JournalStore = Pick<Storage, 'getItem' | 'setItem' | 'removeItem'>;

export interface Env<O = unknown> {
  storage: JournalStore | null;
  /** The status or the waiting edits changed. */
  changed(): void;
  /** Every edit is saved, but the draft also holds edits by others. */
  behind(): void;
  /** What the server answered when it saved a batch with these edits. */
  saved?(reply: Record<string, unknown>, patch: readonly O[]): void;
  /** What a call answered that ran between two batches. */
  kept?(reply: Record<string, unknown>): void;
}

/** How one kind of document is saved. `O` is an edit, `D` the document. */
export interface Wire<O, D, T extends Target> {
  /** What messages call the document. */
  noun: string;
  /** Start of its keys in local storage. */
  journal: string;
  request(batch: Batch<O>, target: T): { url: string; method: string; body: string };
  nodeOf(op: O): string;
  /** The server's name for what an edit changes. */
  fieldOf(op: O): string;
  /** Fewer edits with the same result. */
  squash(patch: O[]): O[];
  /** Whether the server takes this much at once. */
  fits(patch: O[]): boolean;
  split(patch: O[]): O[][];
  /** The document in a refusal because of a conflict. */
  theirs(body: Record<string, unknown>): D | null;
  /** The block that has to exist for this edit. */
  needs?(op: O): string | undefined;
  /** The blocks that exist because of this edit. */
  makes?(op: O): string[];
  /** A batch arrived. */
  arrived?(target: T): void;
  /** Why the server would refuse this edit, when that can be said without asking it. */
  refuse?(op: O): string | undefined;
  /** A new edit takes the place of one that the server refused, so what stood there before is the same. */
  replaces?(op: O, refused: O): void;
  /** Whether the server's name for an input means this edit. Only where the order of edits does not matter. */
  isFor?(op: O, field: string): boolean;
}

/** An edit the server does not take, with whatever builds on it. The others go on without it. */
type Refused<O, D> = Batch<O> & { problem: Problem<D> };

export const OTHER_ACCOUNT = t('api.queue.another_account_is_signed_in');

export function newId(): string {
  return crypto.randomUUID().replaceAll('-', '');
}

export function saveHeaders(): Record<string, string> {
  const cookie = typeof document === 'undefined' ? '' : document.cookie;
  return { 'content-type': 'application/json', 'x-csrf-token': csrfFromCookie(cookie) };
}

export function bytes(text: string): number {
  return new TextEncoder().encode(text).length;
}

function retryAfter(res: Response): number {
  const raw = res.headers.get('retry-after');
  if (!raw) return 0;
  const seconds = Number(raw);
  const ms = Number.isFinite(seconds) ? seconds * 1000 : Date.parse(raw) - Date.now();
  return Math.min(Math.max(ms || 0, 0), MAX_RETRY_AFTER_MS);
}

function readClash<D>(body: Record<string, unknown>, read: (body: Record<string, unknown>) => D | null): Clash<D> | null {
  const { revision, overlaps, meetings, by } = body;
  const theirs = read(body);
  if (body.error !== 'conflict' || typeof revision !== 'number' || !theirs || !Array.isArray(overlaps)) return null;
  return {
    revision,
    by: isRecord(by) && typeof by.name === 'string' ? { name: by.name, you: by.you === true } : null,
    overlaps: overlaps.filter(
      (o): o is Overlap => isRecord(o) && typeof o.node === 'string' && typeof o.field === 'string',
    ),
    meetings: Array.isArray(meetings) ? (meetings as Meeting[]) : [],
    theirs,
  };
}

async function readOutcome<D>(
  res: Response,
  { noun, theirs }: { noun: string; theirs(body: Record<string, unknown>): D | null },
): Promise<Outcome<D>> {
  const body: unknown = await res.json().catch(() => null);
  const { status } = res;
  // A proxy or a sign-in page can answer 200 without the edit having been saved.
  if (res.ok && isRecord(body) && typeof body.revision === 'number') return { kind: 'ok', body };
  if (res.ok || status === 408 || status === 425 || status === 429 || status >= 500) {
    const why = status === 507 && isRecord(body) && typeof body.message === 'string' ? body.message : undefined;
    return { kind: 'again', offline: false, after: retryAfter(res), why };
  }
  // Some answers only repeat their code, as in `{error: "validation", message: "validation"}`.
  const said = isRecord(body) && typeof body.message === 'string' && body.message !== body.error ? body.message : '';
  const field = isRecord(body) && typeof body.field === 'string' ? body.field : undefined;
  const stop = (reason: Problem['reason'], message: string, clash?: Clash<D>): Outcome<D> => ({
    kind: 'stop',
    problem: { reason, message, field, clash },
  });
  if (status === 401) return { kind: 'stop', problem: signedOut(body, t('api.queue.youre_signed_out_sign_in')) };
  // A rule or another role came while this page was open. The sign-in page says how to go on.
  if (isRecord(body) && body.error === 'two_factor_required') return stop('signin', said);
  const design = isRecord(body) && body.error === 'needs_design';
  if (status === 403 && !design) return stop('denied', t('api.queue.you_dont_have_permission_to', { noun }));
  if (status === 404 || status === 410) return stop('gone', t('api.queue.this_was_deleted', { noun }));
  if (isRecord(body) && body.error === 'other_account') return stop('signin', OTHER_ACCOUNT);
  const clash = status === 409 && isRecord(body) ? readClash(body, theirs) : null;
  if (clash) return stop('conflict', said || t('api.queue.someone_else_changed_this', { noun }), clash);
  // Named, the message stands next to its input and needs no introduction.
  return stop('rejected', !said ? t('api.queue.the_server_refused_this_edit') : field ? said : t('api.queue.the_server_refused_this_edit_2', { said }));
}

export class Queue<O, D, T extends Target = Target> {
  client: string;
  /** Draft revision the document on screen includes. */
  base?: number;
  /** Nothing is sent until the user decides, or `wake` finds that it can go on. */
  private halt?: Problem<D>;
  /** Goes up with every edit and reply, to notice that something happened during a request. */
  ticks = 0;
  private items: Batch<O>[];
  private refused: Refused<O, D>[] = [];
  /** The draft holds something the screen does not show. */
  behind = false;
  private busy = false;
  private hold = false;
  private closed = false;
  private dropped = false;
  /** Fields the user chose to overwrite, up to which revision. Holds until the screen is up to date. */
  private agreed = new Map<string, number>();
  private editedAt = 0;
  private pause = PAUSE_MS;
  private tries = 0;
  private retryAt = 0;
  private offline = false;
  private why?: string;
  /** What somebody who waited was told, while the edits had to be sent again. */
  private told?: string;
  private timer?: ReturnType<typeof setTimeout>;
  private waiters: { resolve(): void; reject(e: Error): void }[] = [];

  constructor(
    private wire: Wire<O, D, T>,
    readonly target: T,
    private env: Env<O>,
    left?: { client: string; items: Batch<O>[] },
  ) {
    this.client = left?.client ?? newId();
    // A tab that crashed may have sent these. The ids make a second try safe, a changed batch would not be.
    this.items = (left?.items ?? []).map(({ batch, client, patch, at, base, accept, yields }) => ({ batch, client, patch, at, base, accept, yields, tried: true }));
    if (left) this.write();
  }

  get waiting(): readonly Batch<O>[] {
    return [...this.refused, ...this.items];
  }

  /** Edits that belong on the screen: not those that were given up. */
  get shown(): readonly Batch<O>[] {
    return this.waiting.filter((batch) => batch.yields === undefined);
  }

  get idle(): boolean {
    return !this.items.length && !this.refused.length && !this.busy;
  }

  /** What the user has to decide next. */
  get problem(): Problem<D> | undefined {
    return this.halt ?? this.refused[0]?.problem;
  }

  /** Every edit that was refused, by the input it was made in. */
  get refusals(): Problem<D>[] {
    return this.refused.map((r) => r.problem);
  }

  get status(): Status<D> {
    if (this.problem) return { kind: 'stopped', problem: this.problem };
    if (this.retryAt && this.items.length) return { kind: 'waiting', offline: this.offline, ...(this.why && { why: this.why }) };
    if (!this.idle) return { kind: 'saving' };
    return { kind: this.dropped ? 'loading' : 'saved' };
  }

  push(patch: O[]): void {
    const free = patch.filter((op) => !this.joins(op));
    for (const { accept, patch: ops } of this.byAnswer(free)) {
      const last = this.items.at(-1);
      const open = last && !last.tried && last.base === this.base && last.accept === accept;
      const merged = open ? this.wire.squash([...last.patch, ...ops]) : null;
      if (last && merged && this.wire.fits(merged)) last.patch = merged;
      else {
        for (const part of this.wire.split(this.wire.squash(ops))) {
          this.items.push({ base: this.base, accept, batch: newId(), client: this.client, patch: part, at: Date.now() });
        }
      }
    }
    this.editedAt = Date.now();
    this.pause = PAUSE_MS;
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
    if (this.halt || (!this.busy && !this.items.length)) return Promise.reject(new Error(this.problem?.message));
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
      const { user } = this.target;
      const reply = await work({ base: this.base, client: this.client, batch: newId(), user });
      if (isRecord(reply)) {
        this.saved(reply);
        this.env.kept?.(reply);
      }
      return reply;
    } finally {
      this.busy = false;
      this.moved();
      this.next();
    }
  }

  /** Try again at once: the connection is back, the user signed in or pressed Retry. */
  retry(): void {
    this.items.unshift(...this.refused.splice(0).map(({ problem: _, ...item }) => item));
    this.go();
  }

  private go(): void {
    this.halt = undefined;
    this.retryAt = 0;
    this.moved();
    void this.pump();
  }

  /** Something suggests a request would work now. Unlike `retry`, never repeats an edit that was refused. */
  wake(): void {
    if (this.halt ? this.halt.reason === 'signin' : this.retryAt && this.offline) this.go();
  }

  /** Do not send anything until the user acts or `wake` finds that it can go on. */
  stop(problem: Problem<D>): void {
    if (this.halt) return;
    this.halt = problem;
    this.fail(problem.message);
    this.moved();
  }

  /** The document on screen is now `revision`, plus the waiting edits as far as they fit. */
  synced(revision: number | undefined): void {
    this.base = revision;
    this.behind = this.waiting.length > 0;
    this.dropped = false;
    this.agreed.clear();
    this.env.changed();
  }

  /** The draft is at `revision` on the server. */
  notice(revision: number): void {
    if (!this.idle || this.base === undefined) return;
    if (revision !== this.base) this.behind = true;
    if (this.behind) this.env.behind();
  }

  /**
   * Answer to a conflict: save my edits over theirs. That covers what the user was shown. An edit
   * made since the question came up, to something else, is compared like any other.
   */
  keepMine(): void {
    const clash = this.halt?.clash;
    if (!clash) return;
    const { revision, overlaps } = clash;
    for (const { node, field } of overlaps) this.agreed.set(`${node} ${field}`, revision);
    this.items = this.items.flatMap((item, i) => {
      // The refused edit was compared as a whole. Without overlaps, nothing could be compared.
      if (!i || !overlaps.length) return [{ ...item, accept: revision }];
      const parts = this.byAnswer(item.patch);
      if (parts.length === 1) return [{ ...item, accept: parts[0].accept ?? item.accept }];
      return item.tried ? [item] : parts.map((part) => ({ ...item, ...part, batch: newId() }));
    });
    this.go();
  }

  /**
   * Answer to a conflict: leave what they wrote where the two overlap, and save the rest. What is given up
   * goes to the server all the same, which keeps it in the history. The screen may show the dropped text a
   * moment longer, so an edit made on top of it still counts as made on the old page.
   */
  useTheirs(): void {
    const clash = this.halt?.clash;
    if (!clash) return;
    const { overlaps, revision } = clash;
    const gone = new Set(overlaps.filter((o) => o.gone).map((o) => o.node));
    const theirs = new Set(overlaps.map((o) => `${o.node} ${o.field}`));
    // There is nothing left that these could change, or no field that the server could compare.
    this.drop((op) => gone.has(this.wire.nodeOf(op)) || this.isLost(op, gone) || (theirs.has(this.nameOf(op)) && !this.isField(op)));
    const given = (op: O) => !theirs.size || theirs.has(this.nameOf(op));
    this.items = this.items.flatMap((item, i) => {
      const patch = item.patch.filter(given);
      const rest = item.patch.filter((op) => !given(op));
      if (!patch.length) return [item];
      // It may have arrived under this name already. In part it would be another edit.
      if (i && item.tried) return rest.length ? [item] : [{ ...item, yields: revision }];
      const out = [{ ...item, patch, yields: revision, batch: newId() }];
      return rest.length ? [...out, { ...item, patch: rest, batch: newId() }] : out;
    });
    this.settle();
  }

  /** Give up the refused edit. When it is the page or the account that is refused, give up all of them. */
  discard(): void {
    const { halt } = this;
    if (!halt) {
      if (!this.refused.shift()) return;
      this.behind = true;
      this.dropped = true;
      return this.settle();
    }
    const { reason } = halt;
    this.refused = [];
    this.drop(() => true);
    // There is no page left to load.
    if (reason === 'gone') this.dropped = false;
    this.settle();
  }

  /** The document is gone, and nobody wants what was still to be saved. */
  forget(): void {
    this.items = [];
    this.refused = [];
    this.behind = false;
    this.halt = undefined;
    this.moved();
    this.next();
  }

  /** The tab is going away. What the browser still sends may be lost, so the journal stays. */
  close(): void {
    this.closed = true;
    if (!this.waiting.length) return;
    const item = this.items[0];
    if (item && !this.busy && !this.halt) {
      item.tried = true;
      const { url, method, body } = this.wire.request(item, this.target);
      if (bytes(body) <= MAX_KEEPALIVE_BYTES) {
        void fetch(url, { method, headers: saveHeaders(), body, keepalive: true }).catch(() => {});
      }
    }
    this.write();
  }

  /** The browser brought the tab back from its cache. */
  reopen(): void {
    this.closed = false;
    if (!this.waiting.length) return;
    this.write();
    this.wake();
    this.plan();
  }

  /** The block and field an edit changes, as conflicts name them. */
  private nameOf(op: O): string {
    return `${this.wire.nodeOf(op)} ${this.wire.fieldOf(op)}`;
  }

  /** An edit of a value, not of where a block stands. */
  private isField(op: O): boolean {
    return this.wire.needs?.(op) === undefined && !this.wire.makes?.(op).length && this.wire.fieldOf(op) !== 'block';
  }

  /** An edit goes where a block of `gone` was. */
  private isLost(op: O, gone: Set<string>): boolean {
    const needed = this.wire.needs?.(op);
    return needed !== undefined && gone.has(needed);
  }

  /**
   * What goes into a block the server does not have waits with the edit that was refused. A new value for
   * the same field takes the place of the refused one, and is sent.
   */
  private joins(op: O): boolean {
    const name = this.nameOf(op);
    let waits = false;
    this.refused = this.refused.flatMap((r) => {
      const never = new Set(r.patch.flatMap((o) => this.wire.makes?.(o) ?? []));
      if (never.has(this.wire.nodeOf(op)) || this.isLost(op, never)) {
        waits = true;
        return [{ ...r, patch: this.wire.squash([...r.patch, op]), batch: newId() }];
      }
      const patch = r.patch.filter((o) => this.nameOf(o) !== name);
      if (patch.length === r.patch.length) return [r];
      this.wire.replaces?.(op, r.patch.find((o) => this.nameOf(o) === name)!);
      return patch.length ? [{ ...r, patch, batch: newId() }] : [];
    });
    return waits;
  }

  /** Go on without this edit. Later ones that were waiting behind it may need it. */
  private setAside(item: Batch<O>, problem: Problem<D>): void {
    this.refused.push({ ...item, problem });
    this.items = this.items.flatMap((later) => {
      const patch = later.patch.filter((op) => !this.joins(op));
      if (patch.length === later.patch.length) return [later];
      return patch.length ? [{ ...later, patch, batch: newId() }] : [];
    });
  }

  /** Cut a patch where what the user agreed to overwrite starts or ends. */
  private byAnswer(patch: O[]): { patch: O[]; accept?: number }[] {
    const out: { patch: O[]; accept?: number }[] = [];
    for (const op of patch) {
      const accept = this.agreed.get(this.nameOf(op));
      const last = out.at(-1);
      if (last && last.accept === accept) last.patch.push(op);
      else out.push({ patch: [op], accept });
    }
    return out;
  }

  /**
   * Remove edits, and whatever was done to a block that only existed because of them.
   * A batch that shrinks is a new batch: the server never saved the old one.
   */
  private drop(unwanted: (op: O) => boolean): void {
    const never = new Set<string>();
    this.items = this.items.flatMap((item) => {
      const patch = item.patch.filter((op) => {
        const lost = unwanted(op) || never.has(this.wire.nodeOf(op)) || this.isLost(op, never);
        if (lost) this.wire.makes?.(op).forEach((id) => never.add(id));
        return !lost;
      });
      if (patch.length === item.patch.length) return [item];
      return patch.length ? [{ ...item, patch, batch: newId() }] : [];
    });
    this.behind = true;
    this.dropped = true;
  }

  private settle(): void {
    this.halt = undefined;
    this.retryAt = 0;
    this.moved();
    if (this.items.length) void this.pump();
    else this.next();
  }

  private plan(): void {
    if (this.halt || this.busy || !this.items.length) return;
    clearTimeout(this.timer);
    const { at, tried } = this.items[0];
    const quiet = Math.min(this.editedAt + this.pause, at + STEADY_MS);
    const due = tried ? 0 : this.hold ? this.editedAt + HOLD_MS : quiet;
    this.timer = setTimeout(() => void this.pump(), Math.max(0, Math.max(due, this.retryAt) - Date.now()));
  }

  private async pump(): Promise<void> {
    if (this.busy || this.halt) return;
    const item = this.items[0];
    if (!item) return this.next();
    clearTimeout(this.timer);
    item.tried = true;
    this.busy = true;
    this.moved();
    const outcome = this.unsendable(item) ?? (await this.send(item));
    this.busy = false;
    if (outcome.kind === 'ok') {
      this.items.shift();
      this.tries = 0;
      this.retryAt = 0;
      this.wire.arrived?.(this.target);
      this.saved(outcome.body);
      this.env.saved?.(outcome.body, item.patch);
    } else if (outcome.kind === 'again') {
      this.offline = outcome.offline;
      this.why = outcome.why;
      const backoff = Math.min(1000 * 2 ** this.tries++, MAX_BACKOFF_MS) * (0.75 + Math.random() / 2);
      this.retryAt = Date.now() + Math.max(backoff, outcome.after);
      const message = outcome.why ?? t('api.queue.your_edits_arent_saved_yet');
      if (this.waiters.length) this.told = message;
      this.fail(message);
    } else if (outcome.problem.reason === 'rejected' && item.patch.length > 1) {
      // Close in on the edit that is refused, so the others in the batch are still saved.
      this.items.splice(0, 1, ...this.halves(item.patch, outcome.problem).map((patch) => ({ ...item, patch, batch: newId() })));
    } else if (outcome.problem.reason === 'rejected') {
      this.items.shift();
      this.setAside(item, outcome.problem);
    } else {
      this.halt = outcome.problem;
      this.fail(outcome.problem.message);
    }
    this.moved();
    this.next();
  }

  private halves(patch: O[], { field }: Problem<D>): O[][] {
    const named = field ? patch.filter((op) => this.wire.isFor?.(op, field)) : [];
    if (named.length && named.length < patch.length) return [patch.filter((op) => !named.includes(op)), named];
    const half = patch.length >> 1;
    return [patch.slice(0, half), patch.slice(half)];
  }

  private unsendable({ patch }: Batch<O>): Outcome<D> | undefined {
    for (const op of patch) {
      const message = this.wire.refuse?.(op);
      if (message) return { kind: 'stop', problem: { reason: 'rejected', message, field: this.wire.fieldOf(op) } };
    }
    return undefined;
  }

  private async send(item: Batch<O>): Promise<Outcome<D>> {
    const { url, method, body } = this.wire.request(item, this.target);
    try {
      const res = await fetch(url, {
        method,
        headers: saveHeaders(),
        body,
        keepalive: bytes(body) <= MAX_KEEPALIVE_BYTES,
        signal: AbortSignal.timeout(TIMEOUT_MS),
      });
      return await readOutcome(res, this.wire);
    } catch {
      return { kind: 'again', offline: true, after: 0 };
    }
  }

  private saved(reply: Record<string, unknown>): void {
    if (typeof reply.revision !== 'number') return;
    if (reply.behind === true) this.behind = true;
    // While others' edits are missing here, the document is still based on the older revision.
    else if (!this.behind) this.base = reply.revision;
    // Made while the document was on its way for the first time, so before anybody else could change it.
    for (const item of [...this.items, ...this.refused]) item.base ??= reply.revision;
  }

  private next(): void {
    if (this.items.length) {
      if (this.waiters.length && !this.halt) void this.pump();
      else this.plan();
      return;
    }
    if (this.busy) return;
    if (this.refused.length) return this.fail(this.refused[0].problem.message);
    this.waiters.splice(0).forEach((w) => w.resolve());
    if (this.told) {
      const detail = this.told;
      this.told = undefined;
      globalThis.dispatchEvent?.(new CustomEvent(ARRIVED, { detail }));
    }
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
    const key = this.wire.journal + this.target.page + ':' + this.client;
    try {
      if (!this.waiting.length) storage?.removeItem(key);
      else {
        const { waiting, client, closed, target } = this;
        const journal: Journal<O, T> = { v: 1, ...target, client, at: Date.now(), closed, items: [...waiting] };
        storage?.setItem(key, JSON.stringify(journal));
      }
    } catch {
      // Storage is full or blocked. The edits stay in memory and leaving the page asks first.
    }
  }
}

/** The unsent edits other tabs hold or left behind, oldest first. */
export function readJournals<O, T extends Target>(storage: Storage | null, user: string, prefix: string): Journal<O, T>[] {
  const found: Journal<O, T>[] = [];
  for (let i = 0; storage && i < storage.length; i++) {
    const key = storage.key(i);
    if (!key?.startsWith(prefix)) continue;
    try {
      const journal: unknown = JSON.parse(storage.getItem(key) ?? '');
      if (isRecord(journal) && journal.v === 1 && journal.user === user && Array.isArray(journal.items)) {
        found.push(journal as unknown as Journal<O, T>);
      }
    } catch {
      /* not ours */
    }
  }
  return found.sort((a, b) => a.at - b.at);
}
