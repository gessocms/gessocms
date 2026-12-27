/**
 * What others do, at the moment they do it. One connection for this tab, for as
 * long as somebody can see it. Where there is none, screens ask now and then.
 */
export type Heard = { id: string; revision: number; talk: string } & Record<string, unknown>;
/** The draft on screen, and the name that this tab has in the list of people. */
export interface Open {
  kind: 'page' | 'item';
  id: string;
  client: string;
}

/** After the server had no place left, or went away for good. */
const AGAIN_MS = 60_000;
const RETRIES = 3;

let source: EventSource | undefined;
let about: Open | undefined;
let desks = 0;
let timer: ReturnType<typeof setTimeout> | undefined;
let failed = 0;
let own = '';
let last: Heard | undefined;
let started = false;

/** Whether this draft is heard about right now, so that asking for it can wait. */
export const hears = (id: string): boolean => source?.readyState === 1 && about?.id === id;

/** What was heard last, for a panel that opens after it. */
export const heardLast = (): Heard | undefined => last;

function close(): void {
  clearTimeout(timer);
  source?.close();
  source = undefined;
}

function connect(): void {
  close();
  if (document.hidden || !(about || desks) || typeof EventSource === 'undefined') return;
  own ||= Math.random().toString(36).slice(2) + Date.now().toString(36);
  const query = new URLSearchParams({ client: about?.client ?? own });
  if (about) query.set(about.kind, about.id);
  const mine = (source = new EventSource('/api/editor/stream?' + query));
  mine.addEventListener('open', () => {
    failed = 0;
  });
  mine.addEventListener('draft', (event) => {
    last = JSON.parse((event as MessageEvent<string>).data) as Heard;
    dispatchEvent(new CustomEvent('gesso:draft', { detail: last }));
  });
  mine.addEventListener('desk', () => void dispatchEvent(new Event('gesso:desk')));
  mine.addEventListener('error', () => {
    if (mine !== source) return;
    // The browser comes back by itself after a connection that broke, and not after a refusal.
    if (mine.readyState !== 2 && ++failed < RETRIES) return;
    close();
    timer = setTimeout(connect, AGAIN_MS);
    dispatchEvent(new Event('gesso:quiet'));
  });
}

function start(): void {
  if (started) return;
  started = true;
  document.addEventListener('visibilitychange', () => (document.hidden ? close() : connect()));
  addEventListener('pagehide', close);
  addEventListener('pageshow', (event) => event.persisted && connect());
}

/** Hear about one draft instead of the one before. Returns how to stop. */
export function hearDraft(open: Open): () => void {
  start();
  about = open;
  connect();
  return () => {
    if (about !== open) return;
    about = undefined;
    connect();
  };
}

/** Hear when something new waits for this person. */
export function hearDesk(): () => void {
  start();
  desks++;
  if (!source) connect();
  return () => {
    desks--;
    if (!desks && !about) close();
  };
}
