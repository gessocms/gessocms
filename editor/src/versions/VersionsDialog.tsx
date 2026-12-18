import { useEffect, useState } from 'preact/hooks';
import type { GessoHost, Page } from '../state';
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

const message = (e: unknown) => (e instanceof Error ? e.message : 'Something went wrong.');

/** Wait for pending edits; do not restore if a write failed. */
export async function restoreAfterFlush<T>(flush: () => Promise<void>, run: () => Promise<T>): Promise<T> {
  await flush();
  return run();
}

export function VersionsDialog({ onClose }: { onClose: () => void }) {
  const page = host().useDoc((state) => state.page);
  const siteId = page?.siteId;
  const pageId = page?.id;
  const [items, setItems] = useState<VersionSummary[]>([]);
  const [selected, setSelected] = useState<string>();
  const comparison = items.find((item) => item.id === selected);
  const [name, setName] = useState('');
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);

  const ready = !!(siteId && pageId);
  useEffect(() => {
    setSelected(undefined);
    setItems([]);
    setError('');
    if (!siteId || !pageId) return;
    let active = true;
    void listVersions(siteId, pageId).then(
      (rows) => { if (active) setItems(rows); },
      (err: unknown) => { if (active) setError(message(err)); },
    );
    return () => { active = false; };
  }, [siteId, pageId]);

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
      setItems((old) => [row, ...old.filter((x) => x.id !== row.id)]);
      setName('');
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
      const restored = await restoreAfterFlush(() => host().flushPersist(), () => restoreVersion(siteId, pageId, id));
      if (!host().isNode(restored.root)) throw new Error('Unexpected response from the server.');
      const next: Page = {
        id: restored.id,
        name: restored.name,
        siteId: restored.siteId,
        root: restored.root,
      };
      host().store.load(next);
      onClose();
    } catch (err) {
      setError(message(err));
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
      setItems((old) => old.filter((x) => x.id !== id));
    } catch (err) {
      setError(message(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div class="media-backdrop" onKeyDown={(e) => e.key === 'Escape' && onClose()}>
      <div class={comparison ? 'media-picker version-dialog version-dialog-expanded' : 'media-picker version-dialog'}
        role="dialog" aria-modal="true" aria-label="Versions">
        <header>
          <h2>Versions</h2>
          <button type="button" class="icon-btn" aria-label="Close versions" onClick={onClose}>
            ×
          </button>
        </header>
        {!ready && <p class="content-muted">Load a page to save versions.</p>}
        {ready && (
          <form class="media-upload" onSubmit={save}>
            <input
              type="text"
              aria-label="Version name"
              placeholder="Name this version"
              maxLength={120}
              value={name}
              onInput={(e) => setName(e.currentTarget.value)}
            />
            <button type="submit" disabled={busy}>
              {busy ? 'Saving…' : 'Save version'}
            </button>
          </form>
        )}
        {error && (
          <p role="alert" class="load-error">
            {error}
          </p>
        )}
        <ul class="content-list" aria-label="Saved versions">
          {items.length === 0 ? (
            <li class="content-muted">No versions yet.</li>
          ) : (
            items.map((item) => (
              <li key={item.id}>
                <span>{item.name || 'Unnamed version'}</span>
                <button
                  type="button"
                  class="content-link"
                  disabled={busy}
                  aria-pressed={selected === item.id}
                  onClick={() => setSelected(selected === item.id ? undefined : item.id)}
                >
                  Compare
                </button>
                <button type="button" class="content-link" disabled={busy} onClick={() => void restore(item.id)}>
                  Restore
                </button>
                <button type="button" class="content-link" disabled={busy} onClick={() => void remove(item.id)}>
                  Delete
                </button>
              </li>
            ))
          )}
        </ul>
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
      </div>
    </div>
  );
}
