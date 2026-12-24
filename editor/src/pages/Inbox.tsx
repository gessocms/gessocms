import { useEffect, useRef, useState } from 'preact/hooks';
import { headers } from '../api/csrf';
import type { RequestSummary } from './requestLogic';
import { t } from '../words';

/** What a task is about: a page, or an item of a collection. */
type About = { pageId: string | null; itemId?: string | null };

type CommentTask = About & {
  id: string;
  pageTitle: string;
  body: string;
  authorName: string | null;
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
const FILTERS = { all: t('pages.Inbox.all'), comments: t('pages.Inbox.comments'), approvals: t('pages.Inbox.approvals'), decided: t('pages.Inbox.decided') };
const NOT_LOADED = t('pages.Inbox.couldnt_load_notifications');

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
  const [filter, setFilter] = useState('all');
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
  const wanted = !!opened || filter === 'decided';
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

  const comments = filter === 'approvals' ? [] : (tasks?.comments ?? []);
  const reviews = filter === 'comments' ? [] : (tasks?.reviews ?? []);
  const requests = filter === 'comments' ? [] : (tasks?.requests ?? []);
  const waiting = tasks ? tasks.reviews.length + tasks.requests.length : 0;
  return (
    <section class="inbox" aria-labelledby="inbox-title">
      <h1 id="inbox-title">{t('pages.Inbox.editorial_inbox')}</h1>
      <p class="inbox-intro">{t('pages.Inbox.open_discussions_and_drafts_and')}</p>
      {opened && Requests && (
        <Requests.RequestDialog key={opened} id={opened} close={closeRequest} decided={() => retry((n) => n + 1)} />
      )}
      {requestsFailed && <p role="alert">{t('pages.Inbox.couldnt_open_the_requests_reload')}</p>}
      <div class="view-toggle inbox-filters" role="group" aria-label={t('pages.Inbox.filter_inbox')}>
        {Object.entries(FILTERS).map(([id, label]) => (
          <button type="button" key={id} aria-pressed={filter === id} onClick={() => setFilter(id)}>
            {label}
            {tasks && id !== 'decided' && (
              <span aria-hidden="true">
                {id === 'comments'
                  ? tasks.comments.length
                  : id === 'approvals'
                    ? waiting
                    : tasks.comments.length + waiting}
              </span>
            )}
          </button>
        ))}
      </div>
      {filter === 'decided' ? (
        Requests ? (
          <Requests.DecidedRequests siteId={siteId} open={openRequest} />
        ) : (
          !requestsFailed && <p role="status">{t('pages.Inbox.loading_decisions')}</p>
        )
      ) : failed ? (
        <p role="alert">
          {t('pages.Inbox.couldnt_load_the_inbox')}{' '}
          <button class="quiet" onClick={() => retry(attempt + 1)}>
            {t('pages.Inbox.try_again')}
          </button>
        </p>
      ) : !tasks ? (
        <p role="status">{t('pages.Inbox.loading_inbox')}</p>
      ) : !reviews.length && !comments.length && !requests.length ? (
        <p>
          {filter === 'all'
            ? t('pages.Inbox.youre_all_caught_up')
            : filter === 'comments'
              ? t('pages.Inbox.no_open_comments')
              : t('pages.Inbox.no_pending_approvals')}
        </p>
      ) : (
        <ul class="inbox-list">
          {requests.map((item) => (
            <li key={item.id}>
              <div>
                <small>{t('pages.Inbox.change')} {item.requestedBy || t('pages.Inbox.former_member')}</small>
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
                  {review.status === 'in_review' ? t('pages.Inbox.review') : t('pages.Inbox.changes_requested')} · {review.by || t('pages.Inbox.former_member')}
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
                <small>{t('pages.Inbox.comment')} {comment.authorName || t('pages.Inbox.former_member')}</small>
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
  comment: t('pages.Inbox.left_a_comment'),
  reply: t('pages.Inbox.replied_to_a_comment'),
  mention: t('pages.Inbox.mentioned_you'),
  resolved: t('pages.Inbox.resolved_a_comment'),
  reopened: t('pages.Inbox.reopened_a_comment'),
  review_submitted: t('pages.Inbox.requested_approval'),
  review_approved: t('pages.Inbox.approved_the_review'),
  changes_requested: t('pages.Inbox.requested_changes'),
  review_withdrawn: t('pages.Inbox.withdrew_the_review'),
  request_submitted: t('pages.Inbox.asked_for_approval'),
  request_approved: t('pages.Inbox.approved_your_request'),
  request_declined: t('pages.Inbox.declined_your_request'),
  schedule_cancelled: t('pages.Inbox.cancelled_the_schedule_of'),
};
/** News that nobody in particular caused. */
const eventLabels: Record<string, string> = {
  request_stale: t('pages.Inbox.your_request_is_out_of'),
  schedule_published: t('pages.Inbox.published_on_schedule'),
  schedule_stale: t('pages.Inbox.schedule_stopped'),
  schedule_failed: t('pages.Inbox.scheduled_publishing_failed'),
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
  createdAt: string;
  readAt: string | null;
};
/** What happened, for the line above the title. */
export function noticeLabel(notice: Pick<Notice, 'kind' | 'actorName'>): string {
  return (
    eventLabels[notice.kind] ??
    (notice.actorName || t('pages.Inbox.a_team_member')) + ' ' + (notificationLabels[notice.kind] ?? 'updated')
  );
}

export function noticeLink(notice: Pick<Notice, 'kind' | 'pageId' | 'itemId' | 'threadId' | 'reviewId'>): string {
  if (notice.reviewId) return '?request=' + encodeURIComponent(notice.reviewId);
  return notice.pageId || notice.itemId ? draftLink(notice, notice.threadId) : '?';
}

type Notices = { unreadCount: number; notifications: Notice[] };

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
          setError((current) => (current === NOT_LOADED ? '' : current));
        }
      })
      .catch(() => {
        if (!controller.signal.aborted) setError(NOT_LOADED);
      })
      .finally(() => {
        if (!controller.signal.aborted) setLoading(false);
      });
    return () => controller.abort();
  }, [attempt, saving]);

  useRefresh(reload);

  function refresh() {
    setError('');
    setLoading(true);
    reload((n) => n + 1);
  }

  async function markRead(id?: string) {
    setSaving(true);
    setError('');
    try {
      const path = id ? encodeURIComponent(id) + '/read' : 'read-all';
      const res = await fetch('/api/editor/notifications/' + path, {
        method: 'POST',
        headers: headers(document.cookie),
      });
      if (!res.ok) throw new Error();
      setData(
        (current) =>
          current && {
            unreadCount: id ? Math.max(0, current.unreadCount - 1) : 0,
            notifications: current.notifications.map((notice) =>
              (!id || notice.id === id) && !notice.readAt
                ? { ...notice, readAt: new Date().toISOString() }
                : notice,
            ),
          },
      );
      refresh();
    } catch {
      setError(t('pages.Inbox.couldnt_mark_notifications_as_read'));
    } finally {
      setSaving(false);
    }
  }

  const unread = data?.unreadCount ?? 0;
  return (
    <>
      <button
        type="button"
        class="notification-bell"
        aria-label={unread ? t('pages.Inbox.notifications') + unread + t('pages.Inbox.unread') : t('pages.Inbox.notifications_2')}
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
          <h2 id="notifications-title">{t('pages.Inbox.notifications_2')}</h2>
          <button type="button" onClick={() => dialog.current?.close()}>
            {t('pages.Inbox.close')}
          </button>
        </header>
        {unread > 0 && (
          <button type="button" disabled={saving || loading} onClick={() => void markRead()}>
            {t('pages.Inbox.mark_all_as_read')}
          </button>
        )}
        {error && (
          <p role="alert">
            {error}{' '}
            <button type="button" onClick={refresh}>
              {t('pages.Inbox.try_again')}
            </button>
          </p>
        )}
        {!error && !data && <p role="status">{t('pages.Inbox.loading_notifications')}</p>}
        {data && !data.notifications.length && <p>{t('pages.Inbox.no_notifications_yet')}</p>}
        {!!data?.notifications.length && (
          <ul class="inbox-list">
            {data.notifications.map((notice) => (
              <li key={notice.id} class={notice.readAt ? undefined : 'unread-notice'}>
                <div>
                  <small>{noticeLabel(notice)}</small>
                  <a href={noticeLink(notice)}>{notice.pageTitle}</a>
                  {notice.detail && <p>{notice.detail}</p>}
                  <Time value={notice.createdAt} />
                </div>
                {!notice.readAt && (
                  <button type="button" disabled={saving || loading} onClick={() => void markRead(notice.id)}>
                    {t('pages.Inbox.mark_as_read')}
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
