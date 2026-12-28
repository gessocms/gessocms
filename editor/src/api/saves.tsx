/**
 * Everything that makes the document editable and keeps the edits: undo, the
 * save queue, its status in the top bar, and what other people do to the page.
 * Loaded as assets/saves.js before a page opens.
 */
import { render } from 'preact';
import type { GessoHost } from '../state';
import { enableEditing, sessionStore } from '../state/edits';
import { findNode } from '../state/find';
import { canEdit } from '../state/role';
import { treeStamp } from '../state/history';
import { applyPatch } from '../state/patch';
import type { Node, Page, Patch, Standing } from '../state/types';
import { clipUtf8 } from '../layers/basics';
import { textEditPatch } from '../layers/inlineEdit';
import { withTarget } from '../layers/target';
import type { Lost } from './lost';
import { messageOf } from './message';
import { copyText, sideOf } from './pageEdits';
import { JOURNAL, overlay, readJournals, SaveQueue, type Journal } from './persist';
import { request } from './request';
import { newId, OTHER_ACCOUNT, signedOut as noSession, type Problem } from './queue';
import { SaveStatus, type Person } from './SaveStatus';
import { hearDraft, hears, type Heard } from './stream';
import { abandoned, askAgain, hold, storage } from './tabs';
import { wasOf } from './was';
import { Whereabouts, whoIsAt } from './whereabouts';
import { t } from '../words';

/** Longest a page waits to open while edits left on this device are sent. */
const RECOVER_MS = 6000;
const NOTE_MS = 4000;
const HISTORY_MS = 300;
const OTHER: Problem = { reason: 'signin', message: OTHER_ACCOUNT };

interface Live {
  revision: number;
  editedBy: Person | null;
  people: Person[];
  /** When, by the clock of the server. */
  editedAt: number;
}

export interface Saves {
  /** Send edits to `page` that an earlier tab left on this device, before it is loaded. */
  recover(page: string): Promise<void>;
}

let started: Saves | undefined;

export function startSaves(host: GessoHost): Saves {
  return (started ??= start(host));
}

function start(host: GessoHost): Saves {
  const { store } = host;
  const tab = newId();
  const queues = new Map<string, SaveQueue>();
  let queue: SaveQueue | undefined;
  let live: Live | undefined;
  let offline = false;
  let signedOut: Problem | undefined;
  /** What the edits of this tab were made on. */
  let seenRoot: Node | undefined;
  const whereabouts = new Whereabouts(() => (queue ? presence(queue.target.page) : undefined));
  const meet = () => whereabouts.met(!!live?.people.some(({ you }) => !you));
  /** What somebody else did not choose of what this person wrote on `page`. */
  let lost: (Lost & { page: string }) | undefined;
  /** When the page was opened, by the clock of the server. */
  let since: number | undefined;
  let note = '';
  let noteTimer: ReturnType<typeof setTimeout> | undefined;

  // --- status -------------------------------------------------------------

  let drawing = false;
  const draw = () => {
    if (drawing) return;
    drawing = true;
    queueMicrotask(() => {
      drawing = false;
      const slot = document.getElementById('saves');
      const q = queue;
      if (!slot || !q) return;
      const others = [...queues.values()].filter((o) => o !== q && o.problem);
      const { status, problem } = q;
      render(
        <SaveStatus
          view={{
            status:
              signedOut && q.idle
                ? { kind: 'stopped', problem: signedOut }
                : status,
            offline,
            editable: canEdit(),
            fixed: globalThis.__gesso?.fixed,
            // Oneself in another window is nobody to wait for.
            people: live?.people.filter((person) => !person.you) ?? [],
            here: whoIsAt(live?.people ?? [], typing?.id ?? store.getState().selection ?? '').map(({ name }) => name),
            note,
            noun: t('api.persist.page'),
            waiting: q.waiting.length,
            copy: () => copyText(q.waiting),
            sides: problem?.clash?.overlaps.map((o) => sideOf(o, q.waiting, problem.clash!.theirs.root)) ?? [],
            lostTo: lost?.page === q.target.page ? lost.by : undefined,
            elsewhere: others.map(({ target }) => ({ href: '?page=' + encodeURIComponent(target.page), name: target.name })),
          }}
          act={{
            retry: () => {
              // First find out who is signed in. The answer wakes the queue.
              if (q.problem?.reason !== 'signin') q.retry();
              void poll();
            },
            keepMine: () => q.keepMine(),
            useTheirs() {
              const clash = q.problem?.clash;
              q.useTheirs();
              // The answer brought their version. It is on screen before anything can be typed on the old one.
              if (clash && q === queue && clash.revision > (q.base ?? 0)) show(clash.theirs);
              void poll();
            },
            discard: () => q.discard(),
            bringBack: () => void bringBack(q),
            letGo() {
              lost = undefined;
              draw();
            },
          }}
        />,
        slot,
      );
    });
  };
  const say = (text: string) => {
    note = text;
    clearTimeout(noteTimer);
    noteTimer = setTimeout(() => {
      note = '';
      draw();
    }, NOTE_MS);
    draw();
  };

  /** Whether somebody else decided against words of this person. */
  const mourn = async (before: Node, after: Node) => {
    if (!queue || since === undefined) return;
    const { site, page } = queue.target;
    try {
      const url = './lost.js';
      const { changedBlocks, lostIn }: typeof import('./lost') = await (import.meta.env.DEV ? import('./lost') : import(/* @vite-ignore */ url));
      const found = await lostIn(`/sites/${encodeURIComponent(site)}/pages/${encodeURIComponent(page)}/versions`, changedBlocks(before, after), since);
      if (!found) return;
      lost = { ...found, page };
      draw();
    } catch {
      // It is in the history all the same.
    }
  };
  /** The blocks that somebody else decided about are as this person had them. What they say now stays in the history. */
  const bringBack = async ({ target }: SaveQueue) => {
    const mine = lost;
    if (!mine) return;
    lost = undefined;
    draw();
    try {
      const url = './versions.js';
      const { restoreInto }: typeof import('../versions/VersionsDialog') = await (import.meta.env.DEV ? import('../versions/VersionsDialog') : import(/* @vite-ignore */ url));
      await restoreInto(host, target.site, target.page, mine.version, mine.only);
      say(t('api.saves.yours_is_back'));
    } catch (cause) {
      lost = mine;
      say(messageOf(cause));
    }
  };

  // --- one undo step and one save per gesture -------------------------------

  let gestures = 0;
  // Undo steps outlive a reload, so a name must not be used again after one.
  const name = (kind: string) => kind + tab + ++gestures;
  let pointer: string | undefined;
  let typing: { id: string; gesture: string } | undefined;
  const begin = (kind: string) => {
    pointer = name(kind);
    queue?.gesture(true);
  };
  const end = () => {
    pointer = undefined;
    queue?.gesture(false);
    catchUp();
  };
  const isTyping = (patch: Patch) =>
    !!typing && patch.every((op) => 'prop' in op && op.id === typing?.id && ['text', 'label', 'rich', 'href'].includes(op.prop));
  // A click runs its handlers after pointerup, and they belong to the same gesture.
  const endSoon = () => setTimeout(end);
  addEventListener('pointerdown', () => begin('drag'), true);
  addEventListener('pointerup', endSoon, true);
  addEventListener('pointercancel', endSoon, true);
  addEventListener(
    'pointermove',
    (e) => {
      if (pointer?.startsWith('drag') && !e.buttons) end();
    },
    true,
  );
  // The colour picker is outside the page: only its values reach us, then one `change` when it closes.
  addEventListener(
    'input',
    (e) => {
      if ((e.target as HTMLInputElement).type === 'color' && !pointer) begin('colour');
    },
    true,
  );
  addEventListener(
    'change',
    (e) => {
      if ((e.target as HTMLInputElement).type === 'color') endSoon();
    },
    true,
  );
  addEventListener('message', (e: MessageEvent) => {
    const frame = document.querySelector<HTMLIFrameElement>('.canvas-frame');
    const data: unknown = e.data;
    if (!frame || e.source !== frame.contentWindow || !host.isRecord(data)) return;
    // After a pause, what is typed next can be undone alone.
    if (data.type === 'gesso:step' && typing) typing.gesture = name('type');
    if (data.type !== 'gesso:editing') return;
    typing = typeof data.id === 'string' ? { id: data.id, gesture: name('type') } : undefined;
    if (typing) whereabouts.at(typing.id);
    if (!typing) catchUp();
  });

  // --- other people ---------------------------------------------------------

  /** Show the page as it is on the server, under the edits that are not saved yet. */
  const show = (raw: Page) => {
    const { page } = store.getState();
    if (!page || !queue || !host.isNode(raw.root)) return;
    const next = overlay(raw, queue.shown, applyPatch);
    const changed = treeStamp(page.root) !== treeStamp(next.root);
    if (changed) void mourn(page.root, next.root);
    store.refresh(changed ? next : { ...next, root: page.root });
    seenRoot = next.root;
    queue.synced(raw.revision);
    if (!changed) return;
    const by = live?.revision === raw.revision ? live?.editedBy : null;
    say(by && !by.you ? t('api.saves.s_changes_loaded', { name: by.name }) : t('api.saves.latest_changes_loaded'));
  };

  let pulling = false;
  /** Load what the screen is missing. What stands in the way of that calls `catchUp` when it is over. */
  const pull = async (): Promise<void> => {
    const q = queue;
    if (!q) return;
    q.behind = true;
    if (pulling || !q.idle || pointer) return;
    pulling = true;
    let overtaken = false;
    const { ticks } = q;
    try {
      const res = await fetch('/api/editor/pages/' + encodeURIComponent(q.target.page), {
        signal: AbortSignal.timeout(20_000),
      });
      const raw: unknown = res.ok ? await res.json() : null;
      if (!host.isRecord(raw) || raw.id !== q.target.page || !host.isNode(raw.root)) return;
      // An edit made meanwhile is based on what is on screen.
      overtaken = q !== queue || q.ticks !== ticks;
      if (overtaken || pointer) return;
      const next = raw as unknown as Page;
      const { page } = store.getState();
      if (!page) return;
      if (typing) {
        const mine = findNode(page.root, typing.id);
        const theirs = findNode(next.root, typing.id);
        // Text under the cursor stays until it is saved. The server then compares the two.
        if (!mine || !theirs || treeStamp(mine) !== treeStamp(theirs)) return;
      }
      show(next);
    } catch {
      /* The next poll tries again. */
    } finally {
      pulling = false;
      if (overtaken) catchUp();
    }
  };
  /** Edits that wait to be saved go first. The queue asks for the page once they are. */
  const catchUp = () => {
    if (queue?.behind && queue.idle) void pull();
  };

  const presence = (page: string) =>
    `/api/editor/pages/${encodeURIComponent(page)}/presence?client=${tab}`;
  let polling = false;
  let pollTimer: ReturnType<typeof setTimeout> | undefined;
  const poll = async (): Promise<void> => {
    const q = queue;
    if (!q || polling) return;
    polling = true;
    clearTimeout(pollTimer);
    const { ticks } = q;
    try {
      const res = await fetch(presence(q.target.page), { signal: AbortSignal.timeout(10_000) });
      offline = false;
      const body: unknown = res.ok || res.status === 401 ? await res.json().catch(() => null) : null;
      const known = host.isRecord(body) && typeof body.revision === 'number';
      // Tabs share one sign-in. Edits made by one person must not be saved in the name of another.
      const other = known && !!host.user && body.user !== host.user;
      signedOut = other ? OTHER : res.status === 401 ? noSession(body, t('api.saves.youre_signed_out_sign_in')) : undefined;
      if (other) queues.forEach((each) => each.stop(OTHER));
      else if (q === queue && known) {
        live = body as unknown as Live;
        since ??= live.editedAt;
        meet();
        queues.forEach((each) => each.wake());
        if (q.ticks === ticks) q.notice(live.revision);
      }
    } catch {
      offline = true;
    } finally {
      polling = false;
      later();
      draw();
    }
  };
  let pause = 0;
  const wait = () => (queue ? askAgain(hears(queue.target.page), !!signedOut || queue.problem?.reason === 'signin') : pause);
  const later = () => {
    clearTimeout(pollTimer);
    pause = wait();
    pollTimer = setTimeout(() => void poll(), pause);
  };
  let quiet = () => {};
  const listen = (page?: string) => {
    quiet();
    quiet = page ? hearDraft({ kind: 'page', id: page, client: tab }) : () => {};
  };
  addEventListener('gesso:draft', (event) => {
    const now = (event as CustomEvent<Heard>).detail;
    const q = queue;
    if (!q || now.id !== q.target.page || (host.user && now.user !== host.user)) return;
    offline = false;
    live = now as unknown as Live;
    since ??= live.editedAt;
    meet();
    if (q.idle && !q.waiting.length && now.revision === q.base && host.isRecord(now.standing)) {
      store.setStanding(now.id, now.standing as unknown as Standing);
    }
    q.notice(now.revision);
    draw();
  });
  // Nobody tells any more, so this tab asks again.
  addEventListener('gesso:quiet', () => void poll());

  // --- queues ---------------------------------------------------------------

  const user = () => host.user ?? '';
  const make = (page: Pick<Page, 'id' | 'name'>, site: string, left?: ConstructorParameters<typeof SaveQueue>[2]) => {
    // While more waits, the draft is ahead of what the server speaks of.
    const stands = ({ standing }: Record<string, unknown>) => {
      if (q === queue && !q.waiting.length && host.isRecord(standing)) store.setStanding(page.id, standing as unknown as Standing);
    };
    const q: SaveQueue = new SaveQueue(
      { site, page: page.id, name: page.name, user: user() },
      {
        storage: storage(),
        changed: () => {
          // It has just stopped, and the next question is still far away.
          if (queue && wait() < pause) later();
          draw();
        },
        behind: () => void (q === queue && pull()),
        saved: stands,
        kept: stands,
      },
      left,
    );
    hold(q.client);
    queues.set(page.id, q);
    return q;
  };

  /** Take over what tabs that are gone left behind for `page`. */
  const adopt = async (page: string): Promise<SaveQueue | undefined> => {
    const mine = new Set([...queues.values()].map((q) => q.client));
    const left: Journal[] = [];
    for (const journal of readJournals(storage(), user())) {
      if (journal.page === page && !mine.has(journal.client) && (await abandoned(journal))) left.push(journal);
    }
    const last = left.at(-1);
    if (!last || queues.has(page)) return queues.get(page);
    const q = make({ id: page, name: last.name }, last.site, {
      client: last.client,
      items: left.flatMap((journal) => journal.items),
    });
    for (const { client } of left) if (client !== last.client) storage()?.removeItem(`${JOURNAL}${page}:${client}`);
    return q;
  };

  const open = (raw: Page): Page => {
    for (const [id, q] of queues) if (id !== raw.id && q.idle) queues.delete(id);
    live = undefined;
    since = undefined;
    lost = undefined;
    typing = undefined;
    if (!raw.siteId) {
      queue = undefined;
      listen();
      return raw;
    }
    const q = queues.get(raw.id) ?? make(raw, raw.siteId);
    queue = q;
    const page = q.problem ? raw : overlay(raw, q.shown, applyPatch);
    seenRoot = page.root;
    q.synced(raw.revision);
    listen(raw.id);
    void poll();
    draw();
    return page;
  };

  let sweeping = false;
  /** Edits to pages that are not open are sent as well, not kept until someone opens them. */
  const sweep = async () => {
    if (sweeping) return;
    sweeping = true;
    for (const page of new Set(readJournals(storage(), user()).map((j) => j.page))) {
      if (!queues.has(page)) await (await adopt(page))?.flush().catch(() => {});
    }
    sweeping = false;
    draw();
  };

  let historyTimer: ReturnType<typeof setTimeout> | undefined;
  let writeHistory: (() => void) | undefined;
  const rememberNow = () => {
    clearTimeout(historyTimer);
    historyTimer = undefined;
    writeHistory?.();
    writeHistory = undefined;
  };
  enableEditing(store, {
    guarded: true,
    history: sessionStore(),
    open,
    save(patch) {
      const before = seenRoot;
      seenRoot = store.getState().page?.root;
      queue?.push(patch.map((op) => {
        const node = op.op === 'set' && op.prop === 'text' && before ? findNode(before, op.id) : null;
        const { text, rich } = (node?.props ?? {}) as { text?: unknown; rich?: unknown };
        return rich && typeof text === 'string' && op.op === 'set' && typeof op.value === 'string' ? { ...op, was: wasOf(text, op.value) } : op;
      }));
    },
    takeBack(change, redo, otherwise) {
      const q = queue;
      if (!q) return;
      const { site, page } = q.target;
      const url = `/sites/${encodeURIComponent(site)}/pages/${encodeURIComponent(page)}/changes/${encodeURIComponent(change)}/${redo ? 'keep' : 'undo'}`;
      // The name and the address are not in the step, so the page is read again.
      q.run((seen) => request(url, { method: 'POST', body: seen })).then(() => void (q === queue && pull()), () => {
        otherwise();
        say(t('api.saves.only_the_blocks'));
      });
    },
    gesture: (patch) => (isTyping(patch) ? typing?.gesture : pointer),
    later(write) {
      writeHistory = write;
      historyTimer ??= setTimeout(rememberNow, HISTORY_MS);
    },
  });
  let chosen: string | null = null;
  store.subscribe(() => {
    const { selection } = store.getState();
    if (selection === chosen) return;
    chosen = selection;
    whereabouts.at(selection ?? '');
    if (live?.people.length) draw();
  });
  // The buttons read these from the store, which had nothing to undo until now.
  store.set({});

  host.flushPersist = () => queue?.flush() ?? Promise.resolve();
  host.enqueuePersist = (work) => queue?.run(work) ?? work({});
  host.saveError = () => queue?.problem?.message ?? null;
  host.pageRevision = () => queue?.base;
  host.pullPage = async () => {
    await queue?.flush();
    await pull();
  };
  host.applyPatch = applyPatch;
  host.withTarget = withTarget;
  host.applyTextEdit = (id, text, whole = false) => {
    const { page } = store.getState();
    const node = page && findNode(page.root, id);
    // The writing editor sends clean text, which cannot be cut: it would end inside a table or link.
    if (whole) {
      if (node?.kind !== 'text' || node.props.text === text) return;
      if (clipUtf8(text) !== text) return say(t('api.saves.this_block_is_full_move'));
      return store.apply(withTarget(node, [{ op: 'set', id, prop: 'text', value: text }]));
    }
    const patch = node && textEditPatch(node, text);
    if (patch) store.apply(withTarget(node, patch));
    if (node && clipUtf8(text) !== text) say(t('api.saves.block_full_the_rest_isnt'));
  };

  // --- leaving --------------------------------------------------------------

  addEventListener('beforeunload', (e) => {
    queues.forEach((q) => void q.flush().catch(() => {}));
    if (!host.leaving && [...queues.values()].some((q) => q.waiting.length)) e.preventDefault();
  });
  addEventListener('pagehide', () => {
    rememberNow();
    queues.forEach((q) => q.close());
    if (queue) void fetch(presence(queue.target.page) + '&leaving=true', { keepalive: true }).catch(() => {});
  });
  addEventListener('pageshow', (e) => {
    if (!e.persisted) return;
    queues.forEach((q) => q.reopen());
    void poll();
  });
  document.addEventListener('visibilitychange', () => {
    if (!document.hidden) void poll();
  });
  addEventListener('online', () => void poll());
  addEventListener('offline', () => {
    offline = true;
    draw();
  });

  return {
    async recover(page) {
      const q = queues.get(page) ?? (await adopt(page));
      if (q && !q.idle) {
        await Promise.race([q.flush().catch(() => {}), new Promise((done) => setTimeout(done, RECOVER_MS))]);
      }
      setTimeout(() => void sweep(), RECOVER_MS / 2);
    },
  };
}
