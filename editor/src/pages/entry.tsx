import { useEffect, useState } from 'preact/hooks';
import type { GessoHost } from '../state';
import { createAndSwitch, runPublish, slugError, suggestSlug, titleError } from './flow';

function host(): GessoHost {
  const h = globalThis.__gesso;
  if (!h) throw new Error('gesso not booted');
  return h;
}

const message = (e: unknown) => (e instanceof Error ? e.message : 'Something went wrong.');

/** Top-bar New and Publish. Loaded from assets/pages.js so the initial bundle stays small. */
export function PageActions() {
  const h = host();
  const page = h.useDoc((s) => s.page);
  const writer = h.role === 'owner' || h.role === 'editor';
  const published = page?.publishedAt != null;
  const [note, setNote] = useState('');
  const [open, setOpen] = useState(false);
  const busy = note === '…';
  const err = busy ? '' : note;
  const publish = () => {
    if (!writer || !page || busy) return;
    setNote('…');
    publishCurrent().then(
      () => setNote(''),
      (e: unknown) => setNote(message(e)),
    );
  };
  return (
    <>
      <button type="button" class="text-btn" aria-label="New page" disabled={!writer} onClick={() => setOpen(true)}>
        New
      </button>
      <button
        type="button"
        class="publish"
        disabled={!writer || !page || busy}
        aria-pressed={published}
        aria-busy={busy}
        data-err={err ? '1' : undefined}
        title={err || (busy ? (published ? 'Unpublishing' : 'Publishing') : published ? 'Unpublish' : 'Publish')}
        onClick={publish}
      >
        {busy ? (published ? 'Unpublishing…' : 'Publishing…') : published ? 'Published' : 'Publish'}
        {err && (
          <span class="sr-only" role="alert">
            {err}
          </span>
        )}
      </button>
      {open && <NewPageDialog onClose={() => setOpen(false)} />}
    </>
  );
}

/** Top-bar Publish / Unpublish. Flushes saves first and records the result on the store. */
export function publishCurrent(): Promise<void> {
  const h = host();
  const page = h.store.getState().page;
  return runPublish({
    role: h.role,
    page: page ? { id: page.id, publishedAt: page.publishedAt } : null,
    flush: () => h.flushPersist(),
    sticky: () => h.saveError(),
    cookie: document.cookie,
    post: fetch,
    setPublished: (id, at) => h.store.setPublished(id, at),
  });
}

export function NewPageDialog({ onClose }: { onClose: () => void }) {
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
          load: (next) => h.store.load(next),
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
          {(titleHint || (edited && slugHint)) && <p role="alert">{titleHint || slugHint}</p>}
          {error && <p role="alert">{error}</p>}
          <button type="submit" class="publish" disabled={busy}>
            {busy ? 'Creating…' : 'Create'}
          </button>
        </form>
      </div>
    </div>
  );
}
