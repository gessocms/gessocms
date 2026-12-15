import { useEffect, useState } from 'preact/hooks';
import { csrfFromCookie } from '../api/csrf';
import type { GessoHost } from '../state';
import { createAndSwitch, pageFormAlert, runPublish, showPublishButton, slugError, suggestSlug, titleError, type PublishAction } from './flow';

export { openPage, showPage } from '../nav';

function host(): GessoHost {
  const h = globalThis.__gesso;
  if (!h) throw new Error('gesso not booted');
  return h;
}

const message = (e: unknown) => (e instanceof Error ? e.message : 'Something went wrong.');

/** Top-bar New and Publish. Loaded from assets/pages.js so the initial bundle stays small. */
export function PageActions({ dashboard = false }: { dashboard?: boolean } = {}) {
  const h = host();
  const page = h.useDoc((s) => s.page);
  const writer = h.role === 'owner' || h.role === 'editor';
  const published = page?.publishedAt != null;
  const canPublish = showPublishButton(page);
  const [Account, setAccount] = useState<typeof import('../auth/Account').Account | null>(null);
  const [failed, setFailed] = useState(false);
  const openAccount = async () => {
    const url = './account.js';
    try {
      const mod = import.meta.env.DEV ? await import('../auth/Account') : await import(/* @vite-ignore */ url);
      setAccount(() => mod.Account);
      setFailed(false);
    } catch {
      setFailed(true);
    }
  };
  const [signingOut, setSigningOut] = useState(false);
  const signOut = async () => {
    setSigningOut(true);
    try {
      try {
        await h.flushPersist();
      } catch {
        if (!confirm('Some edits have not been saved. Sign out and lose those changes?')) return;
      }
      const response = await fetch('/api/auth/logout', {
        method: 'POST',
        headers: { 'content-type': 'application/json', 'x-csrf-token': csrfFromCookie(document.cookie) },
        body: '{}',
      });
      if (!response.ok && response.status !== 401) throw new Error();
      location.replace(location.pathname);
    } catch {
      setNote('Couldn’t sign out. Check your connection and try again.');
    } finally {
      setSigningOut(false);
    }
  };
  const [note, setNote] = useState('');
  const [open, setOpen] = useState(false);
  const busy = note === 'publish' || note === 'unpublish';
  const err = busy ? '' : note;
  const publish = (action: PublishAction) => {
    if (!writer || !page || busy) return;
    setNote(action);
    publishCurrent(action).then(
      () => setNote(''),
      (e: unknown) => setNote(message(e)),
    );
  };
  const publishing = busy && note === 'publish';
  const unpublishing = busy && note === 'unpublish';
  return (
    <>
      <button type="button" class="text-btn" aria-label="New page" disabled={!writer} onClick={() => setOpen(true)}>
        {dashboard ? 'New page' : 'New'}
      </button>
      {canPublish && (
        <button
          type="button"
          class="publish"
          disabled={!writer || busy}
          aria-pressed={published}
          aria-busy={publishing}
          data-err={err ? '1' : undefined}
          title={err || (published ? 'Publish changes' : 'Publish')}
          onClick={() => publish('publish')}
        >
          {publishing ? 'Publishing…' : published ? 'Publish changes' : 'Publish'}
        </button>
      )}
      {err && (
        <p class="publish-err" role="alert">
          {err}
        </p>
      )}
      {published && (
        <button
          type="button"
          class="text-btn"
          disabled={!writer || busy}
          aria-busy={unpublishing}
          onClick={() => publish('unpublish')}
        >
          {unpublishing ? 'Unpublishing…' : 'Unpublish'}
        </button>
      )}
      <button type="button" class="account-trigger" onClick={openAccount} aria-haspopup="dialog">
        {failed ? 'Retry account' : 'Account'}
      </button>
      {Account && <Account close={() => setAccount(null)} />}
      <button type="button" class="text-btn" disabled={signingOut || busy} onClick={signOut}>
        Sign out
      </button>
      {open && <NewPageDialog dashboard={dashboard} onClose={() => setOpen(false)} />}
    </>
  );
}

/** Top-bar publish or unpublish. Flushes saves first and records the result on the store. */
export function publishCurrent(action: PublishAction): Promise<void> {
  const h = host();
  const page = h.store.getState().page;
  return runPublish({
    role: h.role,
    action,
    page: page ? { id: page.id, publishedAt: page.publishedAt } : null,
    flush: () => h.flushPersist(),
    sticky: () => h.saveError(),
    cookie: document.cookie,
    post: fetch,
    setPublished: (id, at) => h.store.setPublished(id, at),
  });
}

export function NewPageDialog({ onClose, dashboard }: { onClose: () => void; dashboard?: boolean }) {
  const [title, setTitle] = useState('');
  const [slug, setSlug] = useState('');
  const [edited, setEdited] = useState(false);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const shown = edited ? slug : suggestSlug(title);

  useEffect(() => {
    const input = document.querySelector<HTMLInputElement>('[aria-label="Page title"]');
    input?.focus();
  }, []);

  const submit = async (e: Event) => {
    e.preventDefault();
    if (busy) return;
    const h = host();
    setBusy(true);
    setError('');
    try {
      const page = h.store.getState().page;
      await createAndSwitch(
        { title, slug: shown, siteId: page?.siteId },
        {
          hasPage: !!page,
          flush: () => h.flushPersist(),
          sticky: () => h.saveError(),
          cookie: document.cookie,
          post: fetch,
          nodeOk: h.isNode,
          load: (next) => {
            if (dashboard) {
              location.assign('?page=' + encodeURIComponent(next.id));
              return;
            }
            const show = host().showPage;
            if (show) show(next, 'push');
            else host().store.load(next);
          },
        },
      );
      onClose();
    } catch (err) {
      setError(message(err));
    } finally {
      setBusy(false);
    }
  };

  const slugHint = slugError(shown.trim());
  const titleHint = title.trim() ? titleError(title) : null;
  const alert = pageFormAlert(titleHint || (edited ? slugHint : null), error);

  return (
    <div class="media-backdrop" onKeyDown={(e) => e.key === 'Escape' && onClose()}>
      <div class="media-picker page-dialog" role="dialog" aria-modal="true" aria-label="New page">
        <header>
          <h2>New page</h2>
          <button type="button" class="icon-btn" aria-label="Close new page" onClick={onClose}>
            ×
          </button>
        </header>
        <form class="page-form" onSubmit={submit}>
          <label class="field">
            Title
            <input
              aria-label="Page title"
              value={title}
              onInput={(e) => setTitle(e.currentTarget.value)}
            />
          </label>
          <label class="field">
            Slug
            <input
              aria-label="Page slug"
              value={shown}
              onInput={(e) => {
                setEdited(true);
                setSlug(e.currentTarget.value);
              }}
            />
          </label>
          <p class="content-muted">Leave the slug empty for the home page.</p>
          {alert && <p role="alert">{alert}</p>}
          <button type="submit" class="publish" disabled={busy}>
            {busy ? 'Creating…' : 'Create'}
          </button>
        </form>
      </div>
    </div>
  );
}
