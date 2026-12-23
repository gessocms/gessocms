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

declare global {
  var __gesso: GessoHost | undefined;
}

function host(): GessoHost {
  const h = globalThis.__gesso;
  if (!h) throw new Error('gesso not booted');
  return h;
}

const message = (e: unknown) =>
  e instanceof TypeError ? 'Couldn’t reach the server. Check your connection.' : e instanceof Error ? e.message : 'Something went wrong.';
const when = (ms: number) => new Date(ms).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });

/** After every waiting edit, and only if one of those did not fail. */
export async function restoreInto(h: GessoHost, siteId: string, pageId: string, versionId: string): Promise<void> {
  await h.enqueuePersist(async (seen) => {
    const { root, ...page } = await restoreVersion(siteId, pageId, versionId, seen);
    if (!h.isNode(root)) throw new Error('Unexpected response from the server.');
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
    if (!trimmed) return setError('Name this version.');
    if (versionNameTooLong(trimmed)) return setError('Name is too long.');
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
    <Dialog title="Versions" class={comparison ? 'version-dialog version-dialog-expanded' : 'version-dialog'} onDismiss={onClose}>
      {!ready && <p class="content-muted">Load a page to save versions.</p>}
      {ready && writer && (
        <form class="version-save" onSubmit={save}>
          <Input
            ref={field}
            autofocus
            aria-label="Version name"
            placeholder="Name this version"
            maxLength={120}
            value={name}
            onInput={(e) => setName(e.currentTarget.value)}
          />
          <Button type="submit" variant="primary" disabled={busy}>Save version</Button>
        </form>
      )}
      {error && <p role="alert" class="load-error">{error}</p>}
      {ready && !items && !error && <p role="status" class="content-muted">Loading versions…</p>}
      {!items && error && <Button onClick={() => load(attempt + 1)}>Try again</Button>}
      {items?.length === 0 && (
        <p class="content-muted">No versions yet.{writer && ' Save one before a big change, and you can come back to it.'}</p>
      )}
      <ul ref={list} tabIndex={-1} class="version-list" aria-label="Saved versions">
        {items?.map((item) => {
          const label = 'version-' + item.id;
          return (
            <li key={item.id}>
              <div id={label}>
                <strong>{item.name || 'Unnamed version'}</strong>
                <small><time dateTime={new Date(item.createdAt).toISOString()}>{when(item.createdAt)}</time> · {item.author ?? 'Former member'}</small>
              </div>
              <Button aria-describedby={label} disabled={busy} aria-pressed={selected === item.id}
                onClick={() => setSelected(selected === item.id ? undefined : item.id)}>Compare</Button>
              {writer && <Button aria-describedby={label} disabled={busy} onClick={() => void restore(item.id)}>Restore</Button>}
              {can('delete') && <Button aria-describedby={label} variant="danger" disabled={busy} onClick={() => setDoomed(item)}>Delete</Button>}
            </li>
          );
        })}
      </ul>
      {doomed && (
        <Dialog class="confirm-dialog" title="Delete this version?" onDismiss={() => setDoomed(undefined)}>
          <p>
            “{doomed.name || 'Unnamed version'}” from {when(doomed.createdAt)} is deleted for good. The page stays as it is.
          </p>
          <div class="confirm-actions">
            <Button onClick={() => setDoomed(undefined)}>Keep version</Button>
            <Button
              variant="danger"
              onClick={() => {
                setDoomed(undefined);
                void remove(doomed.id);
              }}
            >
              Delete version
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
