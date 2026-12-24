import { useEffect, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { request } from '../api/request';
import { can } from '../state/role';
import { Button, Dialog } from '../ui/controls';
import { Empty, Skeleton } from '../ui/kit';
import { LoadError, Problem } from '../ui/loaded';
import { Screen } from '../ui/Screen';
import { withApproval } from './approvals';
import type { PageRef } from './PageAddress';
import './trash.css';
import { t } from '../words';

type Gone = { id: string; title: string; slug: string };

const pathOf = (id: string) => '/pages/' + encodeURIComponent(id);

/** Resolves to whether the page is in the trash now. Asks first when visitors would lose something. */
export async function moveToTrash({ id, name, siteId }: PageRef): Promise<boolean> {
  const url = './live.js';
  const { leave }: typeof import('./Live') = import.meta.env.DEV ? await import('./Live') : await import(/* @vite-ignore */ url);
  const go = await leave(id, 'trash', siteId, name);
  if (!go) return false;
  const change = siteId ? { siteId, kind: 'page.trash' as const, targetId: id } : null;
  return !!(await withApproval('delete', change, (headers) => request(pathOf(id) + (go.plan ? '?plan=' + encodeURIComponent(go.plan) : ''), { method: 'DELETE', headers })));
}

/** Pages that were moved to the trash, newest first. */
export function Trash({ siteId, back }: { siteId: string; back: () => void }) {
  const [pages, setPages] = useState<Gone[]>();
  const [attempt, load] = useState(0);
  const [busy, setBusy] = useState(false);
  const [failed, fail] = useState(false);
  const [error, setError] = useState('');
  const [restored, setRestored] = useState<Gone>();
  const [doomed, setDoomed] = useState<Gone>();
  useEffect(() => {
    const c = new AbortController();
    fail(false);
    request<{ pages: Gone[] }>(`/sites/${encodeURIComponent(siteId)}/pages/trashed`, { signal: c.signal }).then(
      (reply) => setPages(reply.pages),
      () => c.signal.aborted || fail(true),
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
    <Screen class="page-trash" title={t('pages.Trash.trash')} about={t('pages.Trash.visitors_cannot_see_these_pages')} back={{ label: t('pages.Library.pages'), onClick: back }}>
      <div role="status">
        {restored && (
          <p class="trash-note">
            {t('pages.Trash.is_back_as_a_draft', { title: restored.title })}{' '}
            <a href={'?page=' + encodeURIComponent(restored.id)}>{t('pages.Trash.open_the_page')}</a>
          </p>
        )}
      </div>
      {error && <Problem>{error}</Problem>}
      {failed ? <LoadError retry={() => load(attempt + 1)}>{t('pages.Trash.failed')}</LoadError>
        : !pages && <Skeleton rows label={t('pages.Trash.loading_the_trash')} />}
      {pages?.length === 0 && <Empty title={t('pages.Trash.the_trash_is_empty')} />}
      {!!pages?.length && (
        <ul class="rows" aria-label={t('pages.Trash.pages_in_the_trash')}>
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
                    {t('pages.Trash.restore')}
                  </Button>
                )}
                {can('purge') && (
                  <Button aria-describedby={'gone-' + page.id} disabled={busy} onClick={() => setDoomed(page)}>
                    {t('pages.Trash.delete_forever')}
                  </Button>
                )}
              </div>
            </li>
          ))}
        </ul>
      )}
      {doomed && (
        <Dialog class="confirm-dialog" title={t('pages.Trash.delete_forever_2', { title: doomed.title })} onDismiss={() => setDoomed(undefined)}>
          <p>{t('pages.Trash.its_content_saved_versions_comments')}</p>
          <div class="confirm-actions">
            <Button onClick={() => setDoomed(undefined)}>{t('pages.Trash.keep_it_in_the_trash')}</Button>
            <Button
              variant="danger"
              onClick={() => {
                setDoomed(undefined);
                void run(doomed, () => request(pathOf(doomed.id) + '/permanent', { method: 'DELETE' }));
              }}
            >
              {t('pages.Trash.delete_forever')}
            </Button>
          </div>
        </Dialog>
      )}
    </Screen>
  );
}
