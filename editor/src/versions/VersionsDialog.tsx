import { useEffect, useRef, useState } from 'preact/hooks';
import type { GessoHost } from '../state';
import { can } from '../state/role';
import { Button, Dialog, Input } from '../ui/controls';
import {
  deleteVersion,
  listVersions,
  restoreVersion,
  saveVersion,
  versionNameTooLong,
  type VersionSummary,
} from './api';
import { Comparison } from './Comparison';
import { t } from '../words';

declare global {
  var __gesso: GessoHost | undefined;
}

function host(): GessoHost {
  const h = globalThis.__gesso;
  if (!h) throw new Error(t('versions.VersionsDialog.gesso_not_booted'));
  return h;
}

const message = (e: unknown) =>
  e instanceof TypeError ? t('versions.VersionsDialog.couldnt_reach_the_server_check') : e instanceof Error ? e.message : t('versions.VersionsDialog.something_went_wrong');
const when = (ms: number) => new Date(ms).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });

/** After every waiting edit, and only if one of those did not fail. */
export async function restoreInto(h: GessoHost, siteId: string, pageId: string, versionId: string): Promise<void> {
  await h.enqueuePersist(async (seen) => {
    const { root, ...page } = await restoreVersion(siteId, pageId, versionId, seen);
    if (!h.isNode(root)) throw new Error(t('versions.VersionsDialog.unexpected_response_from_the_server'));
    h.store.load({ ...page, root });
    return page;
  });
}

export function VersionsDialog({ onClose }: { onClose: () => void }) {
  const page = host().useDoc((state) => state.page);
  const siteId = page?.siteId;
  const pageId = page?.id;
  const [items, setItems] = useState<VersionSummary[]>();
  const [attempt, load] = useState(0);
  const field = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLUListElement>(null);
  const writer = can('edit');
  const [selected, setSelected] = useState<string>();
  const comparison = items?.find((item) => item.id === selected);
  const [name, setName] = useState('');
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const [doomed, setDoomed] = useState<VersionSummary>();

  const ready = !!(siteId && pageId);
  useEffect(() => {
    setSelected(undefined);
    setItems(undefined);
    setError('');
    if (!siteId || !pageId) return;
    let active = true;
    void listVersions(siteId, pageId).then(
      (rows) => { if (active) setItems(rows); },
      (err: unknown) => { if (active) setError(message(err)); },
    );
    return () => { active = false; };
  }, [siteId, pageId, attempt]);

  const save = async (e: Event) => {
    e.preventDefault();
    if (!siteId || !pageId) return;
    const trimmed = name.trim();
    if (!trimmed) return setError(t('versions.VersionsDialog.name_this_version'));
    if (versionNameTooLong(trimmed)) return setError(t('versions.VersionsDialog.name_is_too_long'));
    setBusy(true);
    setError('');
    try {
      await host().flushPersist();
      const row = await saveVersion(siteId, pageId, trimmed);
      setItems((old) => [row, ...(old ?? []).filter((x) => x.id !== row.id)]);
      setName('');
      field.current?.focus();
    } catch (err) {
      setError(message(err));
    } finally {
      setBusy(false);
    }
  };

  const restore = async (id: string) => {
    if (!siteId || !pageId) return;
    setBusy(true);
    setError('');
    try {
      await restoreInto(host(), siteId, pageId, id);
      onClose();
    } catch (err) {
      setError(message(err));
      void host().pullPage?.().catch(() => {});
    } finally {
      setBusy(false);
    }
  };

  const remove = async (id: string) => {
    if (!siteId || !pageId) return;
    setBusy(true);
    setError('');
    try {
      await deleteVersion(siteId, pageId, id);
      setItems((old) => old?.filter((x) => x.id !== id));
      list.current?.focus();
    } catch (err) {
      setError(message(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog title={t('versions.VersionsDialog.versions')} class={comparison ? 'version-dialog version-dialog-expanded' : 'version-dialog'} onDismiss={onClose}>
      {!ready && <p class="content-muted">{t('versions.VersionsDialog.load_a_page_to_save')}</p>}
      {ready && writer && (
        <form class="version-save" onSubmit={save}>
          <Input
            ref={field}
            autofocus
            aria-label={t('versions.VersionsDialog.version_name')}
            placeholder={t('versions.VersionsDialog.name_this_version_2')}
            maxLength={120}
            value={name}
            onInput={(e) => setName(e.currentTarget.value)}
          />
          <Button type="submit" variant="primary" disabled={busy}>{t('versions.VersionsDialog.save_version')}</Button>
        </form>
      )}
      {error && <p role="alert" class="load-error">{error}</p>}
      {ready && !items && !error && <p role="status" class="content-muted">{t('versions.VersionsDialog.loading_versions')}</p>}
      {!items && error && <Button onClick={() => load(attempt + 1)}>{t('versions.VersionsDialog.try_again')}</Button>}
      {items?.length === 0 && (
        <p class="content-muted">{t('versions.VersionsDialog.no_versions_yet')}{writer && t('versions.VersionsDialog.save_one_before_a_big')}</p>
      )}
      <ul ref={list} tabIndex={-1} class="version-list" aria-label={t('versions.VersionsDialog.saved_versions')}>
        {items?.map((item) => {
          const label = 'version-' + item.id;
          return (
            <li key={item.id}>
              <div id={label}>
                <strong>{item.name || t('versions.VersionsDialog.unnamed_version')}</strong>
                <small><time dateTime={new Date(item.createdAt).toISOString()}>{when(item.createdAt)}</time> · {item.author ?? t('versions.VersionsDialog.former_member')}</small>
              </div>
              <Button aria-describedby={label} disabled={busy} aria-pressed={selected === item.id}
                onClick={() => setSelected(selected === item.id ? undefined : item.id)}>{t('versions.VersionsDialog.compare')}</Button>
              {writer && <Button aria-describedby={label} disabled={busy} onClick={() => void restore(item.id)}>{t('versions.VersionsDialog.restore')}</Button>}
              {can('delete') && <Button aria-describedby={label} variant="danger" disabled={busy} onClick={() => setDoomed(item)}>{t('versions.VersionsDialog.delete')}</Button>}
            </li>
          );
        })}
      </ul>
      {doomed && (
        <Dialog class="confirm-dialog" title={t('versions.VersionsDialog.delete_this_version')} onDismiss={() => setDoomed(undefined)}>
          <p>
            {t('versions.VersionsDialog.from_is_deleted_for_good', { name: doomed.name || t('versions.VersionsDialog.unnamed_version'), createdAt: when(doomed.createdAt) })}
          </p>
          <div class="confirm-actions">
            <Button onClick={() => setDoomed(undefined)}>{t('versions.VersionsDialog.keep_version')}</Button>
            <Button
              variant="danger"
              onClick={() => {
                setDoomed(undefined);
                void remove(doomed.id);
              }}
            >
              {t('versions.VersionsDialog.delete_version')}
            </Button>
          </div>
        </Dialog>
      )}
      {comparison && page && siteId && (
        <Comparison
          key={comparison.id}
          siteId={siteId}
          pageId={page.id}
          version={comparison}
          draft={page.root}
          isNode={host().isNode}
        />
      )}
    </Dialog>
  );
}
