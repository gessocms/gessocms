import { useEffect, useRef, useState } from 'preact/hooks';
import { headers } from './api';
import type { RequestSummary } from './requestLogic';
import { APP_CONNECTED, KEY_MADE } from '../connect/notice';

/** What a task is about: a page, or an item of a collection. */
type About = { pageId: string | null; itemId?: string | null };

type CommentTask = About & {
  id: string;
  pageTitle: string;
  body: string;
  authorName: string | null;
  /** Written through a preview link. */
  guest?: boolean;
  createdAt: string;
};

type ReviewTask = About & {
  pageTitle: string;
  status: 'in_review' | 'changes_requested';
  note: string | null;
  /** Who sent it, or asked for the changes, and when. */
  by: string | null;
  at: number | null;
};

type Tasks = { comments: CommentTask[]; reviews: ReviewTask[]; requests: RequestSummary[] };
const filters = ['All', 'Comments', 'Approvals', 'Decided'] as const;

function draftLink({ pageId, itemId }: About, threadId?: string | null) {
  return (
    (itemId ? '?item=' + encodeURIComponent(itemId) : '?page=' + encodeURIComponent(pageId ?? '')) +
    (threadId ? '&comment=' + encodeURIComponent(threadId) : '&review=1')
  );
}

function Time({ value }: { value: string | number }) {
  const date = new Date(value);
  return (
    <time dateTime={date.toISOString()}>
      {date.toLocaleString(undefined, {
        dateStyle: 'medium',
        timeStyle: 'short',
      })}
    </time>
  );
}

async function get<T>(path: string, signal: AbortSignal): Promise<T> {
  const res = await fetch(path, { signal });
  if (!res.ok) throw new Error();
  return res.json();
}

function useRefresh(reload: (update: (n: number) => number) => void) {
  useEffect(() => {
    function check() {
      if (!document.hidden) reload((n) => n + 1);
    }
    window.addEventListener('focus', check);
    document.addEventListener('visibilitychange', check);
    const timer = window.setInterval(check, 60_000);
    return () => {
      window.removeEventListener('focus', check);
      document.removeEventListener('visibilitychange', check);
      window.clearInterval(timer);
    };
  }, [reload]);
}

export function Inbox({ siteId }: { siteId: string }) {
  const [filter, setFilter] = useState<(typeof filters)[number]>('All');
  const [tasks, setTasks] = useState<Tasks>();
  const [failed, setFailed] = useState(false);
  const [attempt, retry] = useState(0);
  useRefresh(retry);
  useEffect(() => {
    const controller = new AbortController();
    setFailed(false);
    void get<Tasks>('/api/editor/sites/' + encodeURIComponent(siteId) + '/inbox', controller.signal)
      .then((data) => {
        if (!controller.signal.aborted) setTasks(data);
      })
      .catch(() => {
        if (!controller.signal.aborted) setFailed(true);
      });
    return () => controller.abort();
  }, [siteId, attempt]);

  // A link from a notification or a mail opens its request here.
  const [opened, openRequest] = useState(() => new URLSearchParams(location.search).get('request'));
  const [Requests, setRequests] = useState<typeof import('./Requests')>();
  const [requestsFailed, failRequests] = useState(false);
  const wanted = !!opened || filter === 'Decided';
  useEffect(() => {
    if (!wanted || Requests) return;
    const url = './requests.js';
    failRequests(false);
    void (import.meta.env.DEV ? import('./Requests') : import(/* @vite-ignore */ url)).then(setRequests, () =>
      failRequests(true),
    );
  }, [wanted, Requests]);
  function closeRequest() {
    openRequest(null);
    const url = new URL(location.href);
    url.searchParams.delete('request');
    history.replaceState(history.state, '', url);
  }

  const comments = filter === 'Approvals' ? [] : (tasks?.comments ?? []);
  const reviews = filter === 'Comments' ? [] : (tasks?.reviews ?? []);
  const requests = filter === 'Comments' ? [] : (tasks?.requests ?? []);
  const waiting = tasks ? tasks.reviews.length + tasks.requests.length : 0;
  return (
    <section class="inbox" aria-labelledby="inbox-title">
      <h1 id="inbox-title">Editorial inbox</h1>
      <p class="inbox-intro">Open discussions, and drafts and changes waiting for a decision.</p>
      {opened && Requests && (
        <Requests.RequestDialog key={opened} id={opened} close={closeRequest} decided={() => retry((n) => n + 1)} />
      )}
      {requestsFailed && <p role="alert">Couldn’t open the requests. Reload to try again.</p>}
      <div class="view-toggle inbox-filters" role="group" aria-label="Filter inbox">
        {filters.map((label) => (
          <button type="button" key={label} aria-pressed={filter === label} onClick={() => setFilter(label)}>
            {label}
            {tasks && label !== 'Decided' && (
              <span aria-hidden="true">
                {label === 'Comments'
                  ? tasks.comments.length
                  : label === 'Approvals'
                    ? waiting
                    : tasks.comments.length + waiting}
              </span>
            )}
          </button>
        ))}
      </div>
      {filter === 'Decided' ? (
        Requests ? (
          <Requests.DecidedRequests siteId={siteId} open={openRequest} />
        ) : (
          !requestsFailed && <p role="status">Loading decisions…</p>
        )
      ) : failed ? (
        <p role="alert">
          Couldn’t load the inbox.{' '}
          <button class="quiet" onClick={() => retry(attempt + 1)}>
            Try again
          </button>
        </p>
      ) : !tasks ? (
        <p role="status">Loading inbox…</p>
      ) : !reviews.length && !comments.length && !requests.length ? (
        <p>
          {filter === 'All'
            ? 'You’re all caught up.'
            : filter === 'Comments'
              ? 'No open comments.'
              : 'No pending approvals.'}
        </p>
      ) : (
        <ul class="inbox-list">
          {requests.map((item) => (
            <li key={item.id}>
              <div>
                <small>Change · <bdi>{item.requestedBy || 'Former member'}</bdi></small>
                <button type="button" class="inbox-open" onClick={() => openRequest(item.id)}>
                  {item.title}
                </button>
                {item.message && <p>{item.message}</p>}
              </div>
              <Time value={item.requestedAt} />
            </li>
          ))}
          {reviews.map((review) => (
            <li key={review.itemId ?? review.pageId}>
              <div>
                <small>
                  {review.status === 'in_review' ? 'Review' : 'Changes requested'} · <bdi>{review.by || 'Former member'}</bdi>
                </small>
                <a href={draftLink(review)}>{review.pageTitle}</a>
                {review.note && <p>{review.note}</p>}
              </div>
              {review.at !== null && <Time value={review.at} />}
            </li>
          ))}
          {comments.map((comment) => (
            <li key={comment.id}>
              <div>
                <small>Comment · <bdi>{comment.authorName || 'Former member'}</bdi>{comment.guest && ' (guest)'}</small>
                <a href={draftLink(comment, comment.id)}>{comment.pageTitle}</a>
                <p>{comment.body}</p>
              </div>
              <Time value={comment.createdAt} />
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

const notificationLabels: Record<string, string> = {
  comment: 'left a comment',
  reply: 'replied to a comment',
  mention: 'mentioned you',
  resolved: 'resolved a comment',
  reopened: 'reopened a comment',
  review_submitted: 'requested approval',
  review_approved: 'approved the review',
  changes_requested: 'requested changes',
  review_withdrawn: 'withdrew the review',
  request_submitted: 'asked for approval',
  request_approved: 'approved your request',
  request_declined: 'declined your request',
  schedule_cancelled: 'cancelled the schedule of',
};
/** News that nobody in particular caused. */
const eventLabels: Record<string, string> = {
  app_connected: APP_CONNECTED,
  key_made: KEY_MADE,
  request_stale: 'Your request is out of date',
  schedule_published: 'Published on schedule',
  schedule_stale: 'Schedule stopped',
  schedule_failed: 'Scheduled publishing failed',
};

type Notice = About & {
  id: string;
  kind: string;
  /** Title of the page or item, or of the request. */
  pageTitle: string;
  threadId: string | null;
  reviewId: string | null;
  detail: string;
  actorName: string | null;
  /** Wrote through a preview link. */
  guest?: boolean;
  /** How many comments of guests are new on this draft. It is about the last one. */
  count?: number;
  createdAt: string;
  readAt: string | null;
};
/** What happened, for the line above the title: words, the name of a person, words. */
export function noticeLabel(notice: Pick<Notice, 'kind' | 'actorName' | 'guest' | 'count'>): [string, string, string] {
  const event = eventLabels[notice.kind];
  if (event) return [event, '', ''];
  const who = notice.actorName || 'A team member';
  if (notice.count! > 1) return [`${notice.count} new comments by guests, the last by `, who, ''];
  return ['', who, (notice.guest ? ' (guest) ' : ' ') + (notificationLabels[notice.kind] ?? 'updated')];
}

/** A name must not turn the words around it, whatever script it is in. */
function Happened({ notice }: { notice: Notice }) {
  const [before, who, after] = noticeLabel(notice);
  return <small>{before}{who && <bdi>{who}</bdi>}{after}</small>;
}

export function noticeLink(notice: Pick<Notice, 'kind' | 'pageId' | 'itemId' | 'threadId' | 'reviewId'>): string {
  if (notice.kind === 'app_connected' || notice.kind === 'key_made') return '?tab=AI%20apps';
  if (notice.reviewId) return '?request=' + encodeURIComponent(notice.reviewId);
  return notice.pageId || notice.itemId ? draftLink(notice, notice.threadId) : '?';
}

type Notices = {
  /** Also those that are not in the list. */
  unreadCount: number;
  notifications: Notice[];
  /** How far this list goes. Reading takes no more than that. */
  seen: { at: string; guests: number };
};

export function NotificationCenter() {
  const dialog = useRef<HTMLDialogElement>(null);
  const [data, setData] = useState<Notices>();
  const [attempt, reload] = useState(0);
  const [error, setError] = useState('');
  const [saving, setSaving] = useState(false);
  const [loading, setLoading] = useState(true);
  const [open, setOpen] = useState(false);
  useEffect(() => {
    if (saving) return;
    const controller = new AbortController();
    setLoading(true);
    void get<Notices>('/api/editor/notifications', controller.signal)
      .then((result) => {
        if (!controller.signal.aborted) {
          setData(result);
          setError((current) => (current === 'Couldn’t load notifications.' ? '' : current));
        }
      })
      .catch(() => {
        if (!controller.signal.aborted) setError('Couldn’t load notifications.');
      })
      .finally(() => {
        if (!controller.signal.aborted) setLoading(false);
      });
    return () => controller.abort();
  }, [attempt, saving]);

  useRefresh(reload);

  function refresh() {
    setError('');
    reload((n) => n + 1);
  }

  async function markRead({ seen }: Notices, id?: string) {
    setSaving(true);
    setError('');
    try {
      const res = await fetch(`/api/editor/notifications/${id ? id + '/read' : 'read-all'}?at=${seen.at}&guests=${seen.guests}`, {
        method: 'POST',
        headers: headers(document.cookie),
      });
      if (!res.ok) throw new Error();
    } catch {
      setError('Couldn’t mark notifications as read.');
    } finally {
      // Loads the list again.
      setSaving(false);
    }
  }

  const unread = data?.unreadCount ?? 0;
  const more = unread - (data?.notifications.filter((notice) => !notice.readAt).length ?? 0);
  return (
    <>
      <button
        type="button"
        class="notification-bell"
        aria-label={unread ? 'Notifications, ' + unread + ' unread' : 'Notifications'}
        aria-haspopup="dialog"
        aria-expanded={open}
        onClick={() => {
          dialog.current?.showModal();
          setOpen(true);
          refresh();
        }}
      >
        <svg
          aria-hidden="true"
          width="18"
          height="18"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          stroke-width="1.5"
          stroke-linejoin="round"
          stroke-linecap="round"
        >
          <path d="M18 8a6 6 0 0 0-12 0c0 7-3 7-3 9h18c0-2-3-2-3-9M10 21h4" />
        </svg>
        {unread > 0 && <span aria-hidden="true">{unread > 99 ? '99+' : unread}</span>}
      </button>
      <dialog
        class="notifications"
        ref={dialog}
        aria-labelledby="notifications-title"
        onClose={() => setOpen(false)}
      >
        <header>
          <h2 id="notifications-title">Notifications</h2>
          <button type="button" onClick={() => dialog.current?.close()}>
            Close
          </button>
        </header>
        {unread > 0 && (
          <button type="button" disabled={saving || loading} onClick={() => void markRead(data!)}>
            Mark all as read
          </button>
        )}
        {error && (
          <p role="alert">
            {error}{' '}
            <button type="button" onClick={refresh}>
              Try again
            </button>
          </p>
        )}
        {!error && !data && <p role="status">Loading notifications…</p>}
        {data && !data.notifications.length && <p>No notifications yet.</p>}
        {more > 0 && <p>{more} more unread follow as you read these. <a href="?tab=Inbox">Open the inbox</a></p>}
        {!!data?.notifications.length && (
          <ul class="inbox-list">
            {data.notifications.map((notice) => (
              <li key={notice.id} class={notice.readAt ? undefined : 'unread-notice'}>
                <div>
                  <Happened notice={notice} />
                  <a href={noticeLink(notice)}>{notice.pageTitle}</a>
                  {notice.detail && <p>{notice.detail}</p>}
                  <Time value={notice.createdAt} />
                </div>
                {!notice.readAt && (
                  <button type="button" disabled={saving || loading} onClick={() => void markRead(data, notice.id)}>
                    Mark as read
                  </button>
                )}
              </li>
            ))}
          </ul>
        )}
      </dialog>
    </>
  );
}
