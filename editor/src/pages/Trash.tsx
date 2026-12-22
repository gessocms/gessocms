import { useEffect, useState } from 'preact/hooks';
import { messageOf, request } from '../api/request';
import { can } from '../state/role';
import { Button, Dialog } from '../ui/controls';
import { withApproval } from './approvals';
import type { PageRef } from './PageAddress';
import './trash.css';

type Gone = { id: string; title: string; slug: string };

const pathOf = (id: string) => '/pages/' + encodeURIComponent(id);

/** Resolves to whether the page is in the trash now. Asks first when visitors would lose something. */
export async function moveToTrash({ id, name, siteId }: PageRef): Promise<boolean> {
  const url = './live.js';
  const { leave }: typeof import('./Live') = import.meta.env.DEV ? await import('./Live') : await import(/* @vite-ignore */ url);
  if (!(await leave(id, 'trash', siteId, name))) return false;
  const change = siteId ? { siteId, kind: 'page.trash' as const, targetId: id } : null;
  return !!(await withApproval('delete', change, (headers) => request(pathOf(id), { method: 'DELETE', headers })));
}

/** Pages that were moved to the trash, newest first. */
export function Trash({ siteId, back }: { siteId: string; back: () => void }) {
  const [pages, setPages] = useState<Gone[]>();
  const [attempt, load] = useState(0);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [restored, setRestored] = useState<Gone>();
  const [doomed, setDoomed] = useState<Gone>();
  useEffect(() => {
    const c = new AbortController();
    setError('');
    request<{ pages: Gone[] }>(`/sites/${encodeURIComponent(siteId)}/pages/trashed`, { signal: c.signal }).then(
      (reply) => setPages(reply.pages),
      (cause) => c.signal.aborted || setError(messageOf(cause)),
    );
    return () => c.abort();
  }, [siteId, attempt]);

  async function run(page: Gone, send: () => Promise<unknown>, done?: () => void) {
    setBusy(true);
    setError('');
    setRestored(undefined);
    try {
      await send();
      setPages((all) => all?.filter((other) => other.id !== page.id));
      done?.();
    } catch (cause) {
      setError(messageOf(cause));
    } finally {
      setBusy(false);
    }
  }

  return (
    <section class="page-trash">
      <button type="button" class="quiet" onClick={back}>
        ← All pages
      </button>
      <h1 class="screen-title">Trash</h1>
      <p>Visitors cannot see these pages. Restore one to work on it again.</p>
      <div role="status">
        {restored && (
          <p class="trash-note">
            “{restored.title}” is back as a draft. Visitors see it once you publish it.{' '}
            <a href={'?page=' + encodeURIComponent(restored.id)}>Open the page</a>
          </p>
        )}
      </div>
      {error && (
        <p role="alert">
          {error} {!pages && <Button onClick={() => load(attempt + 1)}>Try again</Button>}
        </p>
      )}
      {!pages && !error && <p role="status">Loading the trash…</p>}
      {pages?.length === 0 && <p>The trash is empty.</p>}
      {!!pages?.length && (
        <ul aria-label="Pages in the trash">
          {pages.map((page) => (
            <li key={page.id}>
              <div id={'gone-' + page.id}>
                <strong>{page.title}</strong>
                <small>/{page.slug}</small>
              </div>
              <div class="trash-actions">
                {can('delete') && (
                  <Button
                    aria-describedby={'gone-' + page.id}
                    disabled={busy}
                    onClick={() =>
                      void run(
                        page,
                        () => request(pathOf(page.id) + '/restore', { method: 'POST', body: {} }),
                        () => setRestored(page),
                      )
                    }
                  >
                    Restore
                  </Button>
                )}
                {can('purge') && (
                  <Button variant="danger" aria-describedby={'gone-' + page.id} disabled={busy} onClick={() => setDoomed(page)}>
                    Delete forever
                  </Button>
                )}
              </div>
            </li>
          ))}
        </ul>
      )}
      {doomed && (
        <Dialog class="confirm-dialog" title={`Delete “${doomed.title}” forever?`} onDismiss={() => setDoomed(undefined)}>
          <p>Its content, saved versions, comments and reviews are deleted too. This cannot be undone.</p>
          <div class="confirm-actions">
            <Button onClick={() => setDoomed(undefined)}>Keep it in the trash</Button>
            <Button
              variant="danger"
              onClick={() => {
                setDoomed(undefined);
                void run(doomed, () => request(pathOf(doomed.id) + '/permanent', { method: 'DELETE' }));
              }}
            >
              Delete forever
            </Button>
          </div>
        </Dialog>
      )}
    </section>
  );
}
