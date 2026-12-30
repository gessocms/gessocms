/** What stands around every screen of the workspace: what waits for this person, new messages and the way to the site. */
import { useEffect, useState } from 'preact/hooks';
import { request } from '../api/request';
import { hearDesk } from '../api/stream';
import { onRoute } from '../ui/route';
import { API_KEY_MADE, APP_CONNECTED, KEY_MADE } from '../connect/notice';
import { can, everywhere } from '../state/role';
import { DESK } from './deskChanged';
import { t } from '../words';

const EVERY_MS = 60_000;

/** A new page needs a folder that they work on. */
export const addsPages = () => can('edit') && (everywhere() || globalThis.__gesso!.places!.some(({ kind }) => kind === 'folder'));

export interface Waiting {
  /** `review`, `changes`, `request`, `request_back` for one that came back, `suggestion` of an app, `suggested` by a person, `unread`, or the kind of a notification. */
  kind: string;
  /** Of the page or the item, of the request or the suggestion, or of the notification. */
  id: string;
  pageId: string | null;
  itemId: string | null;
  threadId: string | null;
  reviewId: string | null;
  releaseId?: string | null;
  /** The day a review is needed by. */
  dueOn?: string | null;
  title: string;
  by: string | null;
  note: string;
  at: number;
  /** Written through a preview link, under a name nobody has checked. */
  guest: boolean;
  /** How many comments of guests are new on this draft, where the row is about the last one, or how much an app suggests. */
  count: number;
  /** What the language of the page or the item is called, on a site with several. */
  language?: string;
}

/** How far a list goes. Reading takes no more than that. */
export interface Seen {
  at: string;
  guests: number;
}

export interface Desk {
  waiting: Waiting[];
  /** News that the list leaves out. They follow as others are read. */
  more: number;
  seen: Seen;
  /** Conversations of the site that nobody has settled. */
  comments: number;
  messages: { forms: number; unread: number };
  /** Where visitors find the site. Null until a page is online. */
  url: string | null;
  /** Other pages are online, and the home page is not. */
  homeWaits: boolean;
  /** Nobody but this computer can open the site. */
  onlyHere?: boolean;
  /** The site has more than one. */
  languages?: boolean;
  /** This person looks after other sites. */
  installations?: boolean;
  /** One brand with many websites: which side this one is. Absent while that add-on is off. */
  brand?: {
    side: 'office' | 'home' | '';
    /** Questions of locations that wait for an answer. */
    requests: number;
    /** Those of them about what a location wrote. */
    content: number;
  };
}

/** How many rows the list of what waits has. New messages are one of them. */
export const waitsIn = (desk?: Desk) => (desk ? desk.waiting.length + desk.more + (desk.messages.unread ? 1 : 0) : 0);

/** Things that are over: they are told once, and nobody has to do anything. */
const TOLD = ['schedule_published', 'resolved', 'review_approved', 'review_withdrawn', 'request_approved', 'request_declined', 'schedule_cancelled', 'app_connected', 'key_made', 'api_key_made', 'end_done', 'end_cancelled', 'release_approved', 'release_published', 'release_cancelled'];
export const isTold = ({ kind }: Pick<Waiting, 'kind'>): boolean => TOLD.includes(kind);
/** How much of it somebody has to do something about. */
export const asksIn = (desk?: Desk) => waitsIn(desk) - (desk?.waiting.filter(isTold).length ?? 0);

export interface DeskState {
  desk?: Desk;
  failed: boolean;
  reload: () => void;
}

/** Read again when the screen changes, when the window comes back, and once a minute while somebody can see it. */
export function useDesk(siteId?: string): DeskState {
  const [state, set] = useState<{ desk?: Desk; failed: boolean }>({ failed: false });
  const [turn, again] = useState(0);
  const reload = () => again((n) => n + 1);
  useEffect(() => {
    if (!siteId) return;
    const wait = new AbortController();
    request<Desk>(`/sites/${encodeURIComponent(siteId)}/desk`, { signal: wait.signal }).then(
      (desk) => wait.signal.aborted || set({ desk, failed: false }),
      () => wait.signal.aborted || set((old) => ({ ...old, failed: true })),
    );
    return () => wait.abort();
  }, [siteId, turn]);
  useEffect(() => {
    let timer = 0;
    const plan = () => {
      clearInterval(timer);
      if (!document.hidden) timer = window.setInterval(reload, EVERY_MS);
    };
    const back = () => {
      plan();
      if (!document.hidden) reload();
    };
    plan();
    document.addEventListener('visibilitychange', back);
    const quiet = hearDesk();
    const stop = onRoute(reload);
    addEventListener(DESK, reload);
    return () => {
      clearInterval(timer);
      document.removeEventListener('visibilitychange', back);
      stop();
      quiet();
      removeEventListener(DESK, reload);
    };
  }, []);
  return { ...state, reload };
}

/** What people did, after their name. */
const DID: Record<string, string> = {
  review: t('pages.waiting.review'),
  changes: t('pages.waiting.changes'),
  request: t('pages.waiting.request'),
  request_back: t('pages.waiting.changes'),
  location_request: t('pages.waiting.request'),
  unread: t('pages.waiting.unread'),
  comment: t('pages.waiting.comment'),
  reply: t('pages.waiting.reply'),
  mention: t('pages.waiting.mention'),
  resolved: t('pages.waiting.resolved'),
  reopened: t('pages.waiting.reopened'),
  review_submitted: t('pages.waiting.review'),
  review_approved: t('pages.waiting.review_approved'),
  ready: t('pages.waiting.review_approved'),
  release_ready: t('pages.waiting.review_approved'),
  changes_requested: t('pages.waiting.changes'),
  review_withdrawn: t('pages.waiting.review_withdrawn'),
  request_submitted: t('pages.waiting.request'),
  request_approved: t('pages.waiting.request_approved'),
  request_declined: t('pages.waiting.changes'),
  schedule_cancelled: t('pages.waiting.schedule_cancelled'),
  release_review: t('pages.waiting.review'),
  release_changes: t('pages.waiting.changes'),
  release_submitted: t('pages.waiting.review'),
  release_approved: t('pages.waiting.review_approved'),
  release_changes_requested: t('pages.waiting.changes'),
  release_cancelled: t('pages.waiting.schedule_cancelled'),
  release_published: t('pages.waiting.release_published'),
  end_cancelled: t('pages.waiting.end_cancelled'),
};
/** News that nobody in particular caused. */
const EVENTS: Record<string, string> = {
  app_connected: APP_CONNECTED,
  key_made: KEY_MADE,
  api_key_made: API_KEY_MADE,
  request_stale: t('pages.waiting.request_stale'),
  schedule_published: t('pages.waiting.schedule_published'),
  schedule_stale: t('pages.waiting.schedule_stale'),
  schedule_failed: t('pages.waiting.schedule_failed'),
  release_failed: t('pages.waiting.schedule_failed'),
  end_done: t('pages.waiting.end_done'),
  end_failed: t('pages.waiting.end_failed'),
};

type Event = Pick<Waiting, 'kind' | 'by'> & Partial<Pick<Waiting, 'guest' | 'count'>>;

/** What happened, under the title: words, the name of a person, words. */
export function whatHappened({ kind, by, guest, count = 0 }: Event): [string, string, string] {
  if (EVENTS[kind]) return [EVENTS[kind], '', ''];
  if (kind === 'request_back' && !by) return [EVENTS.request_stale!, '', ''];
  const who = by || t('pages.waiting.somebody');
  if (kind === 'release_published' && !by) return [EVENTS.schedule_published!, '', ''];
  if (kind === 'suggestion' || kind === 'suggested') return ['', who, ' ' + t('pages.waiting.suggestion', { count: count || 1 })];
  if (count > 1) return [t('pages.waiting.guests', { count }), who, ''];
  return ['', who, `${guest ? t('pages.Threads.guest') : ''} ${DID[kind] ?? t('pages.waiting.changed')}`];
}

/** Tasks go when they are done. Everything else goes when somebody has read it. */
export const isTask = (kind: string): boolean => ['review', 'changes', 'request', 'request_back', 'location_request', 'suggestion', 'suggested', 'unread', 'release_review', 'release_changes', 'ready', 'release_ready'].includes(kind);

/** Whether the note is what a person wrote, and no sentence of ours. */
export const isSaid = (kind: string): boolean => !/^(schedule|end)_|^release_(failed|cancelled|published)$/.test(kind) && !['app_connected', 'key_made', 'api_key_made'].includes(kind);

/** The word on the button. */
export const nextStep = (kind: string): string =>
  kind.endsWith('ready') ? t('pages.waiting.publish') : ['review', 'request', 'location_request', 'suggestion', 'suggested', 'release_review'].includes(kind) ? t('pages.waiting.look') : kind === 'comment' || kind === 'reply' || kind === 'mention' ? t('pages.waiting.answer') : t('pages.waiting.open');

type Place = Pick<Waiting, 'kind' | 'pageId' | 'itemId' | 'threadId' | 'reviewId'> & Partial<Pick<Waiting, 'id' | 'releaseId'>>;

/** Where it is settled. */
export function placeOf({ kind, id = '', pageId, itemId, threadId, reviewId, releaseId }: Place): string {
  if (kind === 'api_key_made') return '?tab=API%20keys';
  if (kind === 'app_connected' || kind === 'key_made') return '?tab=AI%20apps';
  if (kind === 'location_request') return '?tab=Locations&view=services';
  if (releaseId) return '?release=' + encodeURIComponent(releaseId);
  if (kind === 'suggestion' || (kind === 'suggested' && !threadId)) return '?change=' + encodeURIComponent(id);
  if (reviewId) return '?request=' + encodeURIComponent(reviewId);
  const target = itemId ? '?item=' + encodeURIComponent(itemId) : pageId ? '?page=' + encodeURIComponent(pageId) : '';
  if (!target) return '?tab=Overview';
  // An item says above its fields what should change. The panel would cover them.
  const toFields = kind === 'unread' || (itemId && (kind === 'changes' || kind === 'changes_requested'));
  return target + (threadId ? '&comment=' + encodeURIComponent(threadId) : toFields ? '' : '&review=1');
}
