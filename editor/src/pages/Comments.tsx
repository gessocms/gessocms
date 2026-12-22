import { useEffect, useRef, useState } from 'preact/hooks';
import { can } from '../state/role';
import { headers } from './api';
import { insertMention, matching, mentionAt } from './mentions';
import type { Node } from '../state/types';
import { useUnsaved } from '../ui/unsaved';
import './comments.css';

interface Message {
  id: string;
  authorName: string | null;
  body: string;
  createdAt: string;
}

interface Thread {
  id: string;
  nodeId: string | null;
  status: 'open' | 'resolved';
  messages: Message[];
}

const MAX_BODY_LENGTH = 2000;
const date = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'short' });

function blockLabel(node: Node): string {
  const props = node.props;
  const label =
    'text' in props ? props.text : 'label' in props ? props.label : 'alt' in props ? props.alt : '';
  return (label || node.content)?.trim().slice(0, 80) || node.kind.replace('-', ' ');
}

async function request<T>(url: string, body?: object, signal?: AbortSignal): Promise<T> {
  const response = await fetch(
    url,
    body
      ? {
          method: 'POST',
          headers: headers(document.cookie),
          body: JSON.stringify(body),
          signal,
        }
      : { signal },
  );
  if (!response.ok) {
    const detail = await response.json().catch(() => null);
    throw new Error(
      typeof detail?.message === 'string' ? detail.message : 'Unable to update comments. Try again.',
    );
  }
  return response.json();
}

export function Comments({
  pageId,
  initialThread,
  onClose,
  onReveal,
}: {
  pageId: string;
  initialThread?: string;
  onClose: () => void;
  onReveal: () => void;
}) {
  const host = globalThis.__gesso!;
  const root = host.useDoc((state) => state.page?.root);
  const selection = host.useDoc((state) => state.selection);
  const writer = can('comment');
  const endpoint = '/api/editor/pages/' + encodeURIComponent(pageId) + '/comments';
  const heading = useRef<HTMLHeadingElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const [threads, setThreads] = useState<Thread[]>();
  const [activeId, setActive] = useState(initialThread);
  const [status, setStatus] = useState<Thread['status']>('open');
  const [scope, setScope] = useState<'all' | 'selected'>('all');
  const [composer, setComposer] = useState<{ nodeId: string | null }>();
  const [draft, setDraft] = useState('');
  const { mayClose } = useUnsaved(!!draft.trim());
  const dismiss = () => {
    if (!busy && mayClose()) onClose();
  };
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [attempt, retry] = useState(0);
  const [names, setNames] = useState<string[]>([]);
  const [caret, setCaret] = useState(0);
  const field = useRef<HTMLTextAreaElement>(null);
  const typed = mentionAt(draft, caret);
  const suggested = typed ? matching(names, typed.query) : [];
  const selected = root && selection && selection !== root.id ? host.findNode(root, selection) : undefined;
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
    list.current?.scrollTo({ top: 0 });
    (composer ? field : heading).current?.focus();
  }, [activeId, composer]);
  useEffect(() => {
    const controller = new AbortController();
    setError('');
    request<{ threads: Thread[] }>(endpoint, undefined, controller.signal)
      .then((result) => {
        setThreads(result.threads);
        if (initialThread) {
          const linked = result.threads.find((thread) => thread.id === initialThread);
          if (linked) setStatus(linked.status);
          else {
            setActive(undefined);
            setError('This comment thread is unavailable.');
          }
        }
      })
      .catch(() => {
        if (!controller.signal.aborted) setError('Unable to load comments.');
      });
    return () => controller.abort();
  }, [endpoint, attempt]);

  function mention(name: string) {
    const next = insertMention(draft, caret, name);
    setDraft(next.text);
    setCaret(next.caret);
    requestAnimationFrame(() => {
      field.current?.focus();
      field.current?.setSelectionRange(next.caret, next.caret);
    });
  }

  function back() {
    if (!mayClose()) return;
    setComposer(undefined);
    setActive(undefined);
    setDraft('');
    setError('');
  }

  async function mutate(action: 'create' | 'reply' | 'resolve' | 'reopen') {
    if (busy || !writer) return;
    const text = draft.trim();
    const posting = action === 'create' || action === 'reply';
    if (posting && !text) return;
    setBusy(true);
    setError('');
    try {
      const threadUrl = active && endpoint + '/' + encodeURIComponent(active.id);
      let changed: Thread;
      if (action === 'create' && composer) {
        if (composer.nodeId) {
          await host.flushPersist();
          if (host.saveError()) throw Error('Save the page before commenting on this block.');
        }
        changed = await request<Thread>(endpoint, { body: text, nodeId: composer.nodeId });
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
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : 'Unable to update comments. Try again.');
    } finally {
      setBusy(false);
    }
  }

  function anchor(nodeId: string | null) {
    if (!nodeId) return <span class="comment-target">Page comment</span>;
    const node = root && host.findNode(root, nodeId);
    if (!node) return <span class="comment-target">Block no longer on page</span>;
    return (
      <button
        type="button"
        class="comment-target comment-link"
        title={blockLabel(node)}
        onClick={() => {
          onReveal();
          host.store.select(node.id);
          document
            .querySelector<HTMLIFrameElement>('.canvas-frame')
            ?.contentWindow?.postMessage({ type: 'gesso:reveal', id: node.id }, '*');
          if (matchMedia('(max-width: 600px)').matches) dismiss();
        }}
      >
        ↗ {blockLabel(node)}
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
              ‹ All comments
            </button>
          )}
          <h2 id="comments-title" ref={heading} tabIndex={-1}>
            {composer ? 'New comment' : active ? 'Thread' : 'Comments'}
          </h2>
        </div>
        <button
          type="button"
          class="comments-close"
          aria-label="Close comments"
          disabled={busy}
          onClick={dismiss}
        >
          ×
        </button>
      </header>
      {!active && !composer && threads && (
        <div class="comments-filters">
          <div class="comments-status" aria-label="Thread status" role="group">
            {(['open', 'resolved'] as const).map((value) => (
              <button
                type="button"
                key={value}
                aria-pressed={status === value}
                onClick={() => setStatus(value)}
              >
                {value === 'open' ? 'Open' : 'Resolved'}
              </button>
            ))}
          </div>
          <label>
            <span class="comments-sr">Comment scope</span>
            <select
              value={scope}
              onChange={(event) => setScope(event.currentTarget.value === 'selected' ? 'selected' : 'all')}
            >
              <option value="all">All on page</option>
              <option value="selected">Selected block</option>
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
              {active.status === 'open' ? 'Resolve' : 'Reopen'}
            </button>
          )}
          {!writer && <span>{active.status === 'open' ? 'Open' : 'Resolved'}</span>}
        </div>
      )}
      {composer && <div class="comments-context">{anchor(composer.nodeId)}</div>}
      {error && (
        <div class="comments-error" role="alert">
          {error}{' '}
          {!threads && (
            <button type="button" class="comment-link" onClick={() => retry(attempt + 1)}>
              Retry
            </button>
          )}
        </div>
      )}
      {!composer && (
        <div class="comments-scroll" ref={list}>
          {!threads && !error && (
            <p class="comments-empty" role="status">
              Loading comments…
            </p>
          )}
          {active &&
            active.messages.map((message) => (
              <article class="comment-message" key={message.id}>
                <div class="comment-author">
                  <b>{message.authorName || 'Former member'}</b>
                  <time dateTime={message.createdAt}>{date.format(new Date(message.createdAt))}</time>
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
                    {thread.nodeId ? 'Block' : 'Page'} · {thread.messages.length}{' '}
                    {thread.messages.length === 1 ? 'message' : 'messages'}
                  </span>
                  <strong>{first?.authorName || 'Former member'}</strong>
                  <span class="comment-excerpt">{first?.body}</span>
                </button>
              );
            })}
          {!active && visible?.length === 0 && (
            <p class="comments-empty">
              {scope === 'selected' && !selected
                ? 'Select a block on the canvas to see its comments.'
                : `No ${status} comments ${scope === 'selected' ? 'on this block.' : 'on this page.'}`}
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
            {composer ? 'Comment' : 'Reply'}
            <textarea
              value={draft}
              maxLength={MAX_BODY_LENGTH}
              disabled={busy}
              rows={3}
              ref={field}
              onInput={(event) => {
                setDraft(event.currentTarget.value);
                setCaret(event.currentTarget.selectionStart);
              }}
              onKeyUp={(event) => setCaret(event.currentTarget.selectionStart)}
              onClick={(event) => setCaret(event.currentTarget.selectionStart)}
            />
          </label>
          {suggested.length > 0 && (
            <div class="comment-people" role="group" aria-label="Mention somebody">
              {suggested.map((name) => (
                <button type="button" class="comments-secondary" key={name} onClick={() => mention(name)}>
                  @{name}
                </button>
              ))}
            </div>
          )}
          <button
            type="submit"
            class="comments-primary"
            disabled={
              busy || !draft.trim() || !!(composer?.nodeId && root && !host.findNode(root, composer.nodeId))
            }
          >
            {composer ? 'Post comment' : 'Post reply'}
          </button>
        </form>
      )}
      {writer && threads && !active && !composer && (
        <footer>
          <button type="button" class="comments-primary" onClick={() => setComposer({ nodeId: null })}>
            Comment on page
          </button>
          {selected && (
            <button
              type="button"
              class="comments-secondary"
              onClick={() => setComposer({ nodeId: selected.id })}
            >
              Comment on block
            </button>
          )}
        </footer>
      )}
    </section>
  );
}
