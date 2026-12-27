import { messageOf } from '../api/message';
import { useEffect, useRef, useState } from 'preact/hooks';
import { can } from '../state/role';
import { headers } from '../api/csrf';
import { heardLast } from '../api/stream';
import { insertMention, matching, mentionAt } from './mentions';
import { useUnsaved } from '../ui/unsaved';
import './comments.css';
import { readable } from '../ui/time';
import { Close } from '../ui/controls';
import { t } from '../words';

interface Message {
  id: string;
  authorName: string | null;
  /** Written through a preview link, under a name that nobody checked. */
  guest?: boolean;
  body: string;
  createdAt: string;
}

interface Thread {
  id: string;
  nodeId: string | null;
  status: 'open' | 'resolved';
  /** Guests of the preview link it came from read it too. */
  shared?: boolean;
  /** What a guest pointed at, as it was then. */
  quote?: string | null;
  /** Another text that somebody typed for this place, and what became of it. */
  changeId?: string | null;
  changeState?: string | null;
  messages: Message[];
}

const BECAME: Record<string, string> = {
  open: t('pages.Threads.nobody_has_decided_about_it'), kept: t('pages.Threads.it_was_kept'), partly_kept: t('pages.Threads.a_part_of_it_was'),
  discarded: t('pages.Threads.it_was_discarded'), published: t('pages.Threads.it_was_kept_and_is'), expired: t('pages.Threads.it_expired'),
};

const MAX_BODY_LENGTH = 2000;
const SHARED_REPLY = t('pages.Threads.reply_guests_with_the_preview');

/** A guest chose the name, so it must not turn the words after it. */
const authorOf = (message?: Pick<Message, 'authorName' | 'guest'>) => (
  <><bdi>{message?.authorName || t('pages.Threads.former_member')}</bdi>{message?.guest && t('pages.Threads.guest')}</>
);

async function request<T>(url: string, body?: object, signal?: AbortSignal, method = body ? 'POST' : 'GET'): Promise<T> {
  const response = await fetch(url, {
    method,
    signal,
    ...(method !== 'GET' && { headers: headers(document.cookie), body: body && JSON.stringify(body) }),
  });
  // Somebody else deleted it first.
  if (method === 'DELETE' && response.status === 404) return undefined as T;
  if (!response.ok) {
    const detail = await response.json().catch(() => null);
    throw new Error(
      typeof detail?.message === 'string' ? detail.message : t('pages.Threads.unable_to_update_comments_try'),
    );
  }
  return response.status === 204 ? (undefined as T) : response.json();
}

/** What the comments are about, and the parts of it that a thread can point at. */
export interface Subject {
  /** Where its threads are. */
  url: string;
  noun: string;
  /** What a part is called: "block", "field". */
  part: string;
  selected?: { id: string; label: string };
  /** Nothing when the part is gone. */
  labelOf: (part: string) => string | undefined;
  /** Bring a part on screen. */
  reveal: (part: string) => void;
  /** The server has to know of a part before somebody comments on it. */
  save: () => Promise<void>;
  /** How to choose a part. */
  hint: string;
}

const sentence = (text: string) => text.charAt(0).toUpperCase() + text.slice(1);

export function Threads({
  about,
  initialThread,
  onClose,
}: {
  about: Subject;
  initialThread?: string;
  onClose: () => void;
}) {
  const writer = can('comment');
  const { url: endpoint, noun, part, selected } = about;
  const heading = useRef<HTMLHeadingElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const [threads, setThreads] = useState<Thread[]>();
  const [activeId, setActive] = useState(initialThread);
  const [status, setStatus] = useState<Thread['status']>('open');
  const [scope, setScope] = useState<'all' | 'selected'>('all');
  const [composer, setComposer] = useState<{ nodeId: string | null }>();
  const [draft, setDraft] = useState('');
  /** The text of the chosen place, and what somebody makes of it. */
  const [other, suggest] = useState<{ was: string; text: string }>();
  const { mayClose } = useUnsaved(!!draft.trim() || (!!other && other.text !== other.was));
  const dismiss = () => {
    if (!busy && mayClose()) onClose();
  };
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [attempt, retry] = useState(0);
  const talk = useRef<string>(undefined);
  const [names, setNames] = useState<string[]>([]);
  const [caret, setCaret] = useState(0);
  const field = useRef<HTMLTextAreaElement>(null);
  const typed = mentionAt(draft, caret);
  const [marked, mark] = useState(0);
  const [doubting, doubt] = useState(false);
  const suggested = typed ? matching(names, typed.query) : [];
  const active = threads?.find((thread) => thread.id === activeId);
  const visible = threads?.filter(
    (thread) => thread.status === status && (scope === 'all' || thread.nodeId === selected?.id),
  );

  useEffect(() => heading.current?.focus(), []);
  useEffect(() => {
    if (!writer) return;
    const controller = new AbortController();
    // Without the list a name can still be typed out in full.
    request<{ people: { name: string }[] }>('/api/editor/people', undefined, controller.signal).then(
      (result) => setNames([...new Set(result.people.map((person) => person.name))]),
      () => {},
    );
    return () => controller.abort();
  }, []);
  useEffect(() => {
    doubt(false);
    list.current?.scrollTo({ top: 0 });
    (composer ? field : heading).current?.focus();
  }, [activeId, composer]);
  useEffect(() => {
    const controller = new AbortController();
    setError('');
    request<{ threads: Thread[] }>(endpoint, undefined, controller.signal)
      .then((result) => {
        setThreads(result.threads);
        if (initialThread && !threads) {
          const linked = result.threads.find((thread) => thread.id === initialThread);
          if (linked) setStatus(linked.status);
          else {
            setActive(undefined);
            setError(t('pages.Threads.this_comment_thread_is_unavailable'));
          }
        }
      })
      .catch(() => {
        if (!controller.signal.aborted) setError(t('pages.Threads.unable_to_load_comments'));
      });
    return () => controller.abort();
  }, [endpoint, attempt]);

  // Somebody else wrote while the list is on screen.
  useEffect(() => {
    const isAbout = (id: string) => endpoint.includes(`/${encodeURIComponent(id)}/`);
    // The connection may have spoken before this list was there. The next news is then a change.
    const before = heardLast();
    talk.current = before && isAbout(before.id) ? before.talk : undefined;
    const heard = (event: Event) => {
      const now = (event as CustomEvent<{ id: string; talk: string }>).detail;
      if (!isAbout(now.id)) return;
      if (talk.current !== undefined && talk.current !== now.talk) retry((n) => n + 1);
      talk.current = now.talk;
    };
    addEventListener('gesso:draft', heard);
    return () => removeEventListener('gesso:draft', heard);
  }, [endpoint]);

  function mention(name: string) {
    const next = insertMention(draft, caret, name);
    setDraft(next.text);
    setCaret(next.caret);
    requestAnimationFrame(() => {
      field.current?.focus();
      field.current?.setSelectionRange(next.caret, next.caret);
    });
  }

  /** Whether the open list of people took the key. */
  function chooses(event: KeyboardEvent): boolean {
    const { key } = event;
    if (!suggested.length || event.isComposing || event.shiftKey) return false;
    // Nothing is being named at the start of the text.
    if (key === 'Escape') setCaret(0);
    else if (key === 'ArrowDown') mark((marked + 1) % suggested.length);
    else if (key === 'ArrowUp') mark((marked || suggested.length) - 1);
    else if (key === 'Enter' || key === 'Tab') mention(suggested[marked]);
    else return false;
    return true;
  }

  function back() {
    if (!mayClose()) return;
    setComposer(undefined);
    setActive(undefined);
    setDraft('');
    suggest(undefined);
    setError('');
  }

  const suggestions = endpoint.replace(/comments$/, 'suggestions');
  /** Show the text of the chosen place, to write another one. */
  async function another(id: string) {
    setBusy(true);
    setError('');
    try {
      await about.save();
      const { text } = await request<{ text: string | null }>(suggestions + '?part=' + encodeURIComponent(id));
      if (text === null) setError(t('pages.Threads.another_text_cannot_be_suggested', { part }));
      else suggest({ was: text, text });
    } catch (failure) {
      setError(messageOf(failure));
    } finally {
      setBusy(false);
    }
  }

  async function mutate(action: 'create' | 'reply' | 'resolve' | 'reopen') {
    if (busy || !writer) return;
    const text = draft.trim();
    const posting = action === 'create' || action === 'reply';
    const offers = action === 'create' && composer?.nodeId && other && other.text !== other.was;
    if (posting && !text && !offers) return;
    setBusy(true);
    setError('');
    try {
      const threadUrl = active && endpoint + '/' + encodeURIComponent(active.id);
      let changed: Thread;
      if (action === 'create' && composer) {
        if (composer.nodeId) await about.save();
        changed = offers ? await request<Thread>(suggestions, { nodeId: composer.nodeId, text: other.text, body: text })
          : await request<Thread>(endpoint, { body: text, nodeId: composer.nodeId });
      } else if (threadUrl) {
        changed =
          action === 'reply'
            ? await request<Thread>(threadUrl + '/replies', { body: text })
            : await request<Thread>(threadUrl, { action });
      } else {
        return;
      }
      setThreads((current) => [changed, ...(current ?? []).filter((thread) => thread.id !== changed.id)]);
      setActive(changed.id);
      setStatus(changed.status);
      setComposer(undefined);
      if (posting) setDraft('');
      suggest(undefined);
    } catch (failure) {
      setError(messageOf(failure));
    } finally {
      setBusy(false);
    }
  }

  /** Only for what a guest began: anybody with a link can write anything there. */
  async function remove(id: string) {
    setBusy(true);
    setError('');
    try {
      await request(endpoint + '/' + encodeURIComponent(id), undefined, undefined, 'DELETE');
      setThreads((current) => current?.filter((thread) => thread.id !== id));
      setDraft('');
      setActive(undefined);
    } catch (failure) {
      setError(messageOf(failure));
    } finally {
      setBusy(false);
    }
  }

  function anchor(nodeId: string | null) {
    if (!nodeId) return <span class="comment-target">{t('pages.Threads.comment', { noun: sentence(noun) })}</span>;
    const label = about.labelOf(nodeId);
    if (label === undefined) return <span class="comment-target">{t('pages.Threads.no_longer_on_this', { part: sentence(part), noun })}</span>;
    return (
      <button
        type="button"
        class="comment-target comment-link"
        title={label}
        onClick={() => {
          about.reveal(nodeId);
          if (matchMedia('(max-width: 600px)').matches) dismiss();
        }}
      >
        ↗ {label}
      </button>
    );
  }

  return (
    <section
      class="comments-panel"
      aria-labelledby="comments-title"
      role="dialog"
      onKeyDown={(event) => {
        if (event.key === 'Escape') {
          event.stopPropagation();
          dismiss();
        }
      }}
    >
      <header>
        <div>
          {(active || composer) && (
            <button type="button" class="comment-link" disabled={busy} onClick={back}>
              {t('pages.Threads.all_comments')}
            </button>
          )}
          <h2 id="comments-title" ref={heading} tabIndex={-1}>
            {composer ? t('pages.Threads.new_comment') : active ? t('pages.Threads.thread') : t('pages.Threads.comments')}
          </h2>
        </div>
        <Close label={t('pages.Threads.close_comments')} disabled={busy} onClick={dismiss} />
      </header>
      {!active && !composer && threads && (
        <div class="comments-filters">
          <div class="comments-status" aria-label={t('pages.Threads.thread_status')} role="group">
            {(['open', 'resolved'] as const).map((value) => (
              <button
                type="button"
                key={value}
                aria-pressed={status === value}
                onClick={() => setStatus(value)}
              >
                {value === 'open' ? t('pages.Threads.open') : t('pages.Threads.resolved')}
              </button>
            ))}
          </div>
          <label>
            <span class="comments-sr">{t('pages.Threads.comment_scope')}</span>
            <select
              value={scope}
              onChange={(event) => setScope(event.currentTarget.value === 'selected' ? 'selected' : 'all')}
            >
              <option value="all">{t('pages.Threads.all_on_this', { noun })}</option>
              <option value="selected">{t('pages.Threads.selected', { part })}</option>
            </select>
          </label>
        </div>
      )}
      {active && (
        <div class="comments-context">
          {anchor(active.nodeId)}
          {writer && (
            <button
              type="button"
              class="comment-link"
              disabled={busy}
              onClick={() => void mutate(active.status === 'open' ? 'resolve' : 'reopen')}
            >
              {active.status === 'open' ? t('pages.Threads.resolve') : t('pages.Threads.reopen')}
            </button>
          )}
          {!writer && <span>{active.status === 'open' ? t('pages.Threads.open') : t('pages.Threads.resolved')}</span>}
          {can('publish') && active.messages[0]?.guest && !doubting && (
            <button type="button" class="comment-link" disabled={busy} onClick={() => doubt(true)}>
              {t('pages.Threads.delete')}
            </button>
          )}
        </div>
      )}
      {active && doubting && (
        <div class="comments-context comments-sure" role="group" aria-label={t('pages.Threads.delete_this_conversation')}>
          <p>{t('pages.Threads.delete_this_conversation_with_every')}</p>
          <button type="button" class="comments-secondary" autoFocus disabled={busy} onClick={() => doubt(false)}>
            {t('pages.Threads.keep_it')}
          </button>
          <button type="button" class="comments-secondary comments-danger" disabled={busy} onClick={() => void remove(active.id)}>
            {t('pages.Threads.delete')}
          </button>
        </div>
      )}
      {composer && <div class="comments-context">{anchor(composer.nodeId)}</div>}
      {error && (
        <div class="comments-error" role="alert">
          {error}{' '}
          {!threads && (
            <button type="button" class="comment-link" onClick={() => retry(attempt + 1)}>
              {t('pages.Threads.retry')}
            </button>
          )}
        </div>
      )}
      {!composer && (
        <div class="comments-scroll" ref={list}>
          {!threads && !error && (
            <p class="comments-empty" role="status">
              {t('pages.Threads.loading_comments')}
            </p>
          )}
          {active?.quote && <blockquote class="comment-quote">{active.quote}</blockquote>}
          {active?.changeId && (
            <p class="comment-change">{t('pages.Threads.another_text_is_suggested_here', { BECAME: BECAME[active.changeState ?? 'open'] })}{' '}
              <a href={'?change=' + encodeURIComponent(active.changeId)}>{active.changeState === 'open' ? t('pages.Threads.review') : t('pages.Threads.see_it')}</a>
            </p>
          )}
          {active &&
            active.messages.map((message) => (
              <article class="comment-message" key={message.id}>
                <div class="comment-author">
                  <b>{authorOf(message)}</b>
                  <time dateTime={message.createdAt}>{readable(Date.parse(message.createdAt))}</time>
                </div>
                <p>{message.body}</p>
              </article>
            ))}
          {!active &&
            visible?.map((thread) => {
              const first = thread.messages[0];
              return (
                <button
                  type="button"
                  class="comment-preview"
                  key={thread.id}
                  onClick={() => {
                    setError('');
                    setActive(thread.id);
                  }}
                >
                  <span class="comment-preview-meta">
                    {thread.nodeId ? about.labelOf(thread.nodeId)?.slice(0, 40) ?? sentence(part) : sentence(noun)} · {thread.messages.length}{' '}
                    {thread.messages.length === 1 ? t('pages.Threads.message') : t('pages.Threads.messages')}
                  </span>
                  <strong>{authorOf(first)}</strong>
                  <span class="comment-excerpt">{first?.body}</span>
                </button>
              );
            })}
          {!active && visible?.length === 0 && (
            <p class="comments-empty">
              {scope === 'selected' && !selected
                ? about.hint
                : status === 'open' ? t('pages.Threads.no_open_comments_on_this', { value: scope === 'selected' ? part : noun })
                : t('pages.Threads.no_resolved_comments_on_this', { value: scope === 'selected' ? part : noun })}
            </p>
          )}
        </div>
      )}
      {writer && (composer || active?.status === 'open') && (
        <form
          class="comment-compose"
          onSubmit={(event) => {
            event.preventDefault();
            void mutate(composer ? 'create' : 'reply');
          }}
        >
          <label>
            {composer ? t('pages.Threads.comment_2') : active?.shared ? SHARED_REPLY : t('pages.Threads.reply')}
            <textarea
              value={draft}
              maxLength={MAX_BODY_LENGTH}
              disabled={busy}
              rows={3}
              ref={field}
              aria-autocomplete="list"
              aria-controls={suggested.length ? 'mentions' : undefined}
              aria-activedescendant={suggested.length ? `mention-${marked}` : undefined}
              onInput={(event) => {
                setDraft(event.currentTarget.value);
                setCaret(event.currentTarget.selectionStart);
                mark(0);
              }}
              onKeyDown={(event) => {
                if (!chooses(event)) return;
                event.preventDefault();
                event.stopPropagation();
              }}
              onKeyUp={(event) => event.key === 'Escape' || setCaret(event.currentTarget.selectionStart)}
              onClick={(event) => setCaret(event.currentTarget.selectionStart)}
            />
          </label>
          {suggested.length > 0 && (
            <div class="comment-people" id="mentions" role="listbox" aria-label={t('pages.Threads.mention_somebody')}>
              {suggested.map((name, i) => (
                <button
                  type="button"
                  class="comments-secondary"
                  key={name}
                  id={`mention-${i}`}
                  role="option"
                  aria-selected={i === marked}
                  tabIndex={-1}
                  onClick={() => mention(name)}
                >
                  @{name}
                </button>
              ))}
            </div>
          )}
          {composer?.nodeId && (other ? (
            <label class="comment-other">{t('pages.Threads.suggested_text')}
              <textarea value={other.text} rows={Math.min(10, 3 + other.text.split('\n').length)} disabled={busy} onInput={(event) => suggest({ ...other, text: event.currentTarget.value })} />
              <small>{t('pages.Threads.nothing_changes_until_somebody_keeps')}</small>
            </label>
          ) : (
            <button type="button" class="comments-secondary" disabled={busy} onClick={() => void another(composer.nodeId!)}>{t('pages.Threads.suggest_another_text')}</button>
          ))}
          <button
            type="submit"
            class="comments-primary"
            disabled={
              busy || (!draft.trim() && !(composer?.nodeId && other && other.text !== other.was)) || !!(composer?.nodeId && about.labelOf(composer.nodeId) === undefined)
            }
          >
            {composer ? t('pages.Threads.post_comment') : t('pages.Threads.post_reply')}
          </button>
        </form>
      )}
      {writer && threads && !active && !composer && (
        <footer>
          <button type="button" class="comments-primary" onClick={() => setComposer({ nodeId: null })}>
            {t('pages.Threads.comment_on', { noun })}
          </button>
          {selected && (
            <button
              type="button"
              class="comments-secondary"
              onClick={() => setComposer({ nodeId: selected.id })}
            >
              {t('pages.Threads.comment_on_2', { part })}
            </button>
          )}
        </footer>
      )}
    </section>
  );
}
