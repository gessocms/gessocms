/**
 * The items that are open, and the edits of those that no longer are. Everything
 * typed goes into the save queue of its item at once; what is on screen is
 * always the server's item with the waiting edits on top. Leaving an item, or
 * losing the connection, stops nothing: the queue goes on, and its journal on
 * this device outlives the tab.
 */
import { useEffect, useReducer } from 'preact/hooks';
import { messageOf } from '../api/message';
import { newId, OTHER_ACCOUNT, signedOut, type Problem } from '../api/queue';
import type { Person, Side } from '../api/SaveStatus';
import { request } from '../api/request';
import type { Lost } from '../api/lost';
import { Whereabouts } from '../api/whereabouts';
import { hearDraft, hears, type Heard } from '../api/stream';
import { abandoned, askAgain, hold, storage } from '../api/tabs';
import { wasOf } from '../api/was';
import { isRecord } from '../state/guards';
import { edited, NEW } from '../state/standing';
import type { Standing } from '../state/types';
import { collectionsChanged, getCollection, getItem } from './api';
import type { MediaItem } from '../media/api';
import { same, startValues, type Choice, type Collection, type Content, type Data, type ItemDoc, type Value } from './model';
import { begins, type Begins } from './own';
import { propName, propText } from './words';
import { itemJournals, ItemQueue, JOURNAL, SEO, SLUG, valueOf, withEdits, type ItemJournal, type ItemOp, type ItemTarget } from './wire';
import { t } from '../words';

/** Longest an item waits to open while edits left on this device are sent. */
const RECOVER_MS = 6000;
const NOTE_MS = 4000;
const OTHER: Problem = { reason: 'signin', message: OTHER_ACCOUNT };
const TITLE_BYTES = 120;

/** Names this tab in the list of people. */
const tab = newId();
const open = new Map<string, OpenItem>();
const me = () => globalThis.__gesso?.user ?? '';

export class OpenItem {
  /** What the server has. For an item it does not know yet, an empty one. */
  doc: ItemDoc;
  /** What is on screen. */
  content: Content;
  readonly queue: ItemQueue;
  people: Person[] = [];
  offline = false;
  note = '';
  /** Somebody moved it to the trash or deleted it. */
  gone = false;
  signedOut: Problem | undefined;
  /** What somebody else did not choose of what this person wrote. */
  lost: Lost | undefined;
  /** When it was opened, by the clock of the server. */
  private since: number;
  /** Names of the items and files that its fields point at. */
  refs = new Map<string, Choice>();
  media = new Map<string, MediaItem>();
  /** The field the cursor is in. What others write there does not replace it under the cursor. */
  private focused = '';
  private noteTimer?: ReturnType<typeof setTimeout>;
  private editor: Person | null = null;
  private pulling = false;
  private watchers = new Set<() => void>();
  private whereabouts = new Whereabouts(() => (this.fresh || this.gone ? undefined : this.presence));

  constructor(
    public collection: Collection,
    doc: ItemDoc,
    target: Pick<ItemTarget, 'fresh' | 'start'>,
    left?: ConstructorParameters<typeof ItemQueue>[2],
  ) {
    this.doc = doc;
    this.since = doc.updated_at;
    this.queue = new ItemQueue(
      { site: collection.site_id, page: doc.id, name: doc.title, user: me(), collection: collection.id, ...target },
      {
        storage: storage(),
        changed: () => this.tell(),
        behind: () => void this.pull(),
        saved: (reply) => {
          if (reply.id === doc.id) this.show(reply as unknown as ItemDoc);
        },
      },
      left,
    );
    hold(this.queue.client);
    this.content = withEdits(doc, this.patches());
    this.named();
    this.learn(doc);
    if (!target.fresh) this.queue.synced(doc.revision);
    open.set(doc.id, this);
  }

  private get presence(): string {
    return `/api/editor/items/${encodeURIComponent(this.id)}/presence?client=${tab}`;
  }

  get id(): string {
    return this.doc.id;
  }

  /** The server does not know of this item yet. */
  get fresh(): boolean {
    return !!this.queue.target.fresh;
  }

  /** What visitors see, and what waits, with the edits that are not saved yet. */
  get standing(): Standing {
    return this.queue.idle ? this.doc.standing : edited(this.doc.standing);
  }

  /** Nothing was typed into this new item. */
  get untouched(): boolean {
    return this.fresh && this.queue.idle;
  }

  watch(watcher: () => void): () => void {
    this.watchers.add(watcher);
    return () => this.watchers.delete(watcher);
  }

  get watched(): boolean {
    return this.watchers.size > 0;
  }

  tell(): void {
    this.watchers.forEach((watcher) => watcher());
  }

  /** Unsaved edits are known by the title they have here. */
  private named(): void {
    const title = this.content.data[this.collection.title_field ?? ''];
    if (typeof title === 'string') this.queue.target.name = clip(title);
  }

  private patches() {
    return this.queue.shown.map((batch) => batch.patch);
  }

  /** Whether a field holds several paragraphs. Two people can write in one of these. */
  private isLong(prop: string, ...types: string[]): boolean {
    return types.includes(this.collection.fields.find((field) => field.key === prop)?.type ?? '');
  }

  /** Remember names of things that a field may point at from now on. */
  learn({ refs = [], media = [] }: { refs?: Choice[]; media?: MediaItem[] }): void {
    refs.forEach((ref) => this.refs.set(ref.id, ref));
    media.forEach((file) => this.media.set(file.id, file));
  }

  say(note: string): void {
    this.note = note;
    clearTimeout(this.noteTimer);
    this.noteTimer = setTimeout(() => {
      this.note = '';
      this.tell();
    }, NOTE_MS);
    this.tell();
  }

  /** `before` is what the control showed until now, where that can be older than what is known here. */
  set(prop: string, value: Value | undefined, before?: string): void {
    const now = valueOf(this.content, prop);
    if (same(now ?? null, value ?? null)) return;
    const op: ItemOp = { id: this.id, prop, value };
    if (this.isLong(prop, 'richtext', 'longtext')) op.was = wasOf(before ?? String(now ?? ''), String(value ?? ''));
    this.content = withEdits(this.content, [[op]]);
    this.named();
    this.queue.push([op]);
  }

  /** The paragraph that the cursor is in, for the others. */
  writes(prop: string, paragraph: number): void {
    if (prop === this.focused) this.whereabouts.at(`${prop}/${paragraph}`);
  }

  focus(prop: string): void {
    if (prop === this.focused) return;
    this.focused = prop;
    this.whereabouts.at(prop);
    if (this.queue.behind) return void this.pull();
    // The server may spell a value differently, for example without a space at its end.
    this.content = withEdits(this.doc, this.patches());
    this.tell();
  }

  /** Take over what the server has, under the edits that are not saved yet. */
  show(doc: ItemDoc): void {
    const { queue, focused } = this;
    const others = queue.behind;
    this.learn(doc);
    let next = withEdits(doc, this.patches());
    if (focused) {
      const value = valueOf(this.content, focused);
      if (!same(value, valueOf(next, focused))) {
        // An article takes in the paragraphs of others around the cursor, once its own words are all in `doc`.
        const joins = this.isLong(focused, 'richtext') && !queue.waiting.length;
        // Other words under the cursor stay until they are saved. The server then compares the two.
        if (others && !joins) return this.tell();
        if (!joins) next = withEdits(next, [[{ id: this.id, prop: focused, value }]]);
      }
    }
    const differs = others ? propsOf(this.content, next).filter((prop) => !same(valueOf(this.content, prop) ?? null, valueOf(next, prop) ?? null)) : [];
    const changed = differs.length > 0;
    this.doc = doc;
    this.content = next;
    if (others || queue.base !== doc.revision) queue.synced(doc.revision);
    if (changed) this.say(this.editor && !this.editor.you ? t('collections.desk.s_changes_loaded', { name: this.editor.name }) : t('collections.desk.latest_changes_loaded'));
    else this.tell();
    if (changed) void this.mourn(differs);
  }

  private get versions(): string {
    return `/sites/${encodeURIComponent(this.collection.site_id)}/items/${encodeURIComponent(this.id)}/versions`;
  }

  /** Whether somebody else decided against words of this person. */
  private async mourn(props: string[]): Promise<void> {
    try {
      const url = './lost.js';
      const { lostIn }: typeof import('../api/lost') = await (import.meta.env.DEV ? import('../api/lost') : import(/* @vite-ignore */ url));
      const lost = await lostIn(this.versions, props, this.since);
      if (lost) this.keepLost(lost);
    } catch {
      // It is in the history all the same.
    }
  }

  private keepLost(lost?: Lost): void {
    this.lost = lost;
    this.tell();
  }

  letGo(): void {
    this.keepLost();
  }

  /** The fields that somebody else decided about are as this person had them. What they say now stays in the history. */
  async bringBack(): Promise<void> {
    const { lost } = this;
    if (!lost) return;
    this.keepLost();
    this.focused = '';
    try {
      await this.write((seen) => request(`${this.versions}/${encodeURIComponent(lost.version)}/restore`, { method: 'POST', body: { ...seen, only: lost.only } }));
      this.say(t('api.saves.yours_is_back'));
    } catch (cause) {
      this.keepLost(lost);
      this.say(messageOf(cause));
    }
  }

  /** Load what others wrote. Edits that wait to be saved go first. */
  async pull(): Promise<void> {
    const { queue } = this;
    if (this.fresh) return;
    queue.behind = true;
    if (this.pulling || !queue.idle) return;
    this.pulling = true;
    let again = false;
    const { ticks } = queue;
    try {
      const doc = await getItem(this.id, AbortSignal.timeout(20_000));
      // An edit made meanwhile is based on what is on screen.
      again = queue.ticks !== ticks;
      if (!again) this.show(doc);
    } catch {
      /* The next poll tries again. */
    } finally {
      this.pulling = false;
      if (again && queue.behind && queue.idle) void this.pull();
    }
  }

  async poll(): Promise<void> {
    if (this.fresh) return;
    const { queue } = this;
    const { ticks } = queue;
    try {
      const res = await fetch(this.presence, {
        signal: AbortSignal.timeout(10_000),
      });
      this.offline = false;
      this.gone = res.status === 404;
      const body: unknown = res.ok || res.status === 401 ? await res.json().catch(() => null) : null;
      const known = isRecord(body) && typeof body.revision === 'number';
      // Tabs share one sign-in. Edits made by one person must not be saved in the name of another.
      const other = known && !!me() && body.user !== me();
      this.signedOut = other ? OTHER : res.status === 401 ? signedOut(body, t('collections.desk.youre_signed_out_sign_in')) : undefined;
      if (other) open.forEach((each) => each.queue.stop(OTHER));
      else if (known) {
        this.met(body.people);
        this.editor = (body.editedBy as Person | null) ?? null;
        open.forEach((each) => each.queue.wake());
        if (queue.ticks === ticks) queue.notice(body.revision as number);
      }
    } catch {
      this.offline = true;
    }
    this.tell();
  }

  private met(people: unknown): void {
    this.people = Array.isArray(people) ? (people as Person[]) : [];
    this.whereabouts.met(this.people.some(({ you }) => !you));
  }

  /** Somebody did something, and the server says so at once. */
  heard(now: Heard): void {
    if (me() && now.user !== me()) return void this.poll();
    this.offline = false;
    this.met(now.people);
    this.editor = (now.editedBy as Person | null) ?? null;
    const { queue } = this;
    if (queue.idle && now.revision === queue.base && isRecord(now.standing)) {
      this.doc = { ...this.doc, standing: now.standing as unknown as Standing };
    }
    queue.notice(now.revision);
    this.tell();
  }

  leave(): void {
    if (this.fresh) return;
    void fetch(this.presence + '&leaving=true', { keepalive: true }).catch(
      () => {},
    );
  }

  /** Wait until the server has everything. Rejects with a message to show. */
  flush(): Promise<void> {
    return this.queue.flush();
  }

  /** Run a call that changes the draft on the server, after every waiting edit and before later ones. */
  async write(work: (seen: Record<string, unknown>) => Promise<unknown>): Promise<void> {
    await this.queue.run(async (seen) => {
      const reply = await work({ base: seen.base, client: seen.client, user: seen.user });
      if (!isRecord(reply) || reply.id !== this.id) return reply;
      this.learn(reply as Partial<ItemDoc>);
      return reply;
    });
    await this.reload();
  }

  /** Read the item again, for example because it was published. */
  async reload(): Promise<void> {
    const doc = await getItem(this.id);
    this.show(doc);
  }

  /** What a conflict is about, in the words of the form. */
  sides(): Side[] {
    const clash = this.queue.problem?.clash;
    if (!clash) return [];
    const { fields } = this.collection;
    const names = { refs: this.refs, media: this.media };
    this.learn(clash.theirs);
    const text = (content: Content, prop: string) => propText(fields, prop, valueOf(content, prop), names) || t('collections.desk.empty');
    const nothing = t('collections.desk.taken_out');
    return clash.overlaps.flatMap(({ field }) => {
      const what = propName(fields, field);
      const places = clash.meetings.find((meeting) => meeting.field === field)?.places;
      if (!places) return [{ what, mine: text(this.content, field), theirs: text(clash.theirs, field) }];
      const words = (html: string) => propText(fields, field, html, names) || nothing;
      return places.map(({ ours, theirs }) => ({ what, mine: words(ours), theirs: words(theirs) }));
    });
  }

  /** Everything that is not saved, for pasting somewhere safe. */
  copy(): string {
    const { fields } = this.collection;
    const names = { refs: this.refs, media: this.media };
    const props = new Set(this.patches().flatMap((patch) => patch.map((op) => op.prop)));
    return [...props]
      .map((prop) => `${propName(fields, prop)}: ${propText(fields, prop, valueOf(this.content, prop), names)}`)
      .join('\n\n');
  }

  useTheirs(): void {
    const { queue } = this;
    const clash = queue.problem?.clash;
    queue.useTheirs();
    if (clash && clash.revision > (queue.base ?? 0)) {
      this.focused = '';
      this.show(clash.theirs);
    }
    void this.poll();
  }

  discard(): void {
    this.focused = '';
    this.queue.discard();
    this.content = withEdits(this.doc, this.patches());
    this.tell();
  }

  retry(): void {
    // First find out who is signed in. The answer wakes the queue.
    if (this.queue.problem?.reason !== 'signin') this.queue.retry();
    void this.poll();
  }
}

/** Everything that either of the two says something in. */
const propsOf = (...both: Content[]) =>
  [...new Set([SLUG, ...both.flatMap(({ data, seo }) => [...Object.keys(data), ...Object.keys(seo).map((key) => SEO + key)])])];

function clip(text: string): string {
  let out = text.trim();
  while (new TextEncoder().encode(out).length > TITLE_BYTES) out = out.slice(0, -1);
  return out;
}

/** An item as it looks before the first edit reaches the server. */
export function blank(collection: Collection, id: string, own: Begins = {}): ItemDoc {
  return {
    id,
    collection_id: collection.id,
    site_id: collection.site_id,
    slug: '',
    title: '',
    data: { ...startValues(collection.fields), ...own.start },
    seo: {},
    state: 'draft',
    status: 'draft',
    revision: 0,
    created_at: Date.now(),
    created_by: me(),
    updated_at: Date.now(),
    standing: NEW,
    live: null,
    path: null,
    problems: [],
    refs: own.refs ?? [],
    media: [],
  };
}

/** Take over what tabs that are gone left behind for `item`. */
async function adopt(item: string): Promise<ItemJournal | undefined> {
  const mine = new Set([...open.values()].map((o) => o.queue.client));
  const left: ItemJournal[] = [];
  for (const journal of itemJournals(storage(), me())) {
    if (journal.page === item && !mine.has(journal.client) && (await abandoned(journal))) left.push(journal);
  }
  const last = left.at(-1);
  if (!last) return undefined;
  for (const { client } of left) if (client !== last.client) storage()?.removeItem(`${JOURNAL}${item}:${client}`);
  return { ...last, fresh: left.every((journal) => journal.fresh), items: left.flatMap((journal) => journal.items) };
}

function resume(collection: Collection, journal: ItemJournal, doc: ItemDoc, start?: Data): OpenItem {
  const { client, items, fresh } = journal;
  return new OpenItem(collection, doc, { fresh, start }, { client, items });
}

const settled = (item: OpenItem) =>
  Promise.race([item.flush().catch(() => {}), new Promise<void>((done) => setTimeout(done, RECOVER_MS))]);

/** A new item, or one with edits from an earlier tab, that the server may not have yet. */
export async function openFresh(collection: Collection, id: string): Promise<OpenItem> {
  const known = open.get(id);
  if (known) return known;
  const [journal, own] = await Promise.all([adopt(id), begins(collection)]);
  const { start } = own;
  if (!journal) return new OpenItem(collection, blank(collection, id, own), { fresh: true, start });
  const item = resume(collection, journal, blank(collection, id, own), start);
  await settled(item);
  return item;
}

/** Load an item for editing, after sending what an earlier tab left on this device. */
export async function openItem(id: string): Promise<OpenItem> {
  const known = open.get(id);
  if (known) {
    // Its queue may still be busy, or stopped. Then what is on screen is right already.
    if (known.queue.idle) await known.reload();
    return known;
  }
  const journal = await adopt(id);
  if (journal?.fresh) {
    // The address of an item can come before the item: the tab went away while it was being made.
    const item = resume(await getCollection(journal.collection), journal, blank(await getCollection(journal.collection), id));
    await settled(item);
    if (!item.fresh) await item.reload();
    return item;
  }
  const doc = await getItem(id);
  const collection = await getCollection(doc.collection_id);
  if (!journal) return open.get(id) ?? new OpenItem(collection, doc, {});
  const item = resume(collection, journal, doc);
  await settled(item);
  return item;
}

let sweeping = false;
/** Edits to items that are not open are sent as well, not kept until somebody opens them. */
export async function sweepItems(): Promise<void> {
  if (sweeping) return;
  sweeping = true;
  for (const id of new Set(itemJournals(storage(), me()).map((journal) => journal.page))) {
    if (open.has(id)) continue;
    const journal = await adopt(id);
    if (!journal) continue;
    try {
      const collection = await getCollection(journal.collection);
      const item = resume(collection, journal, journal.fresh ? blank(collection, id) : await getItem(id));
      await settled(item);
      if (item.queue.idle && !item.watched) open.delete(id);
    } catch {
      // It stays on this device. Its queue tries again, or asks when the item is opened.
    }
  }
  sweeping = false;
  open.forEach((item) => item.tell());
  collectionsChanged();
}

/** Other items whose edits need a decision. */
export const stuck = (except: string) =>
  [...open.values()].filter((item) => item.id !== except && item.queue.problem).map(({ queue }) => queue.target);

/** Forget an item that is gone, with whatever was still to be saved. */
export function forget(id: string): void {
  const item = open.get(id);
  item?.queue.forget();
  open.delete(id);
}

const unsaved = () => [...open.values()].some((item) => item.queue.waiting.length);
addEventListener('beforeunload', (event) => {
  open.forEach((item) => void item.flush().catch(() => {}));
  if (unsaved() && !globalThis.__gesso?.leaving) event.preventDefault();
});
addEventListener('pagehide', () => open.forEach((item) => item.queue.close()));
addEventListener('pageshow', (event) => {
  if (event.persisted) open.forEach((item) => item.queue.reopen());
});

/** Follow an open item, and tell the others that this person has it open. */
export function useItem(item: OpenItem | undefined): void {
  const [, draw] = useReducer((n: number, _: void) => n + 1, 0);
  useEffect(() => {
    if (!item) return;
    let timer: ReturnType<typeof setTimeout>;
    let gone = false;
    let pause = 0;
    const wait = () => askAgain(hears(item.id), !!item.signedOut || item.queue.problem?.reason === 'signin');
    const later = () => {
      clearTimeout(timer);
      pause = wait();
      timer = setTimeout(poll, pause);
    };
    const stop = item.watch(() => {
      // It has just stopped, and the next question is still far away.
      if (wait() < pause) later();
      draw();
    });
    const poll = async () => {
      clearTimeout(timer);
      await item.poll();
      if (!gone) later();
    };
    void poll();
    const heard = (event: Event) => {
      const now = (event as CustomEvent<Heard>).detail;
      if (now.id === item.id && !item.fresh) item.heard(now);
    };
    const ask = () => void poll();
    addEventListener('gesso:draft', heard);
    addEventListener('gesso:quiet', ask);
    const quiet = item.fresh ? () => {} : hearDraft({ kind: 'item', id: item.id, client: tab });
    const seen = () => void (document.hidden || poll());
    const online = () => {
      item.queue.wake();
      void poll();
    };
    const offline = () => {
      item.offline = true;
      draw();
    };
    const hide = () => item.leave();
    document.addEventListener('visibilitychange', seen);
    addEventListener('online', online);
    addEventListener('offline', offline);
    addEventListener('pagehide', hide);
    return () => {
      gone = true;
      clearTimeout(timer);
      stop();
      quiet();
      removeEventListener('gesso:draft', heard);
      removeEventListener('gesso:quiet', ask);
      item.leave();
      document.removeEventListener('visibilitychange', seen);
      removeEventListener('online', online);
      removeEventListener('offline', offline);
      removeEventListener('pagehide', hide);
      if (item.queue.idle) return void open.delete(item.id);
      // The list somebody goes back to was read before this arrives.
      item.flush().then(
        () => {
          if (!item.watched) open.delete(item.id);
          collectionsChanged();
        },
        () => {},
      );
    };
  }, [item, item?.fresh]);
}
