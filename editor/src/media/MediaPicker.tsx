import { useEffect, useRef, useState } from 'preact/hooks';
import { listMedia, thumbnail, toPicked, uploadMedia, type MediaItem, type PickedImage } from './api';

const message = (error: unknown) => (error instanceof Error ? error.message : 'Something went wrong.');
const formats: Record<string, string> = {
  'image/jpeg': 'JPEG',
  'image/png': 'PNG',
  'image/webp': 'WebP',
  'image/gif': 'GIF',
  'image/svg+xml': 'SVG',
};
const format = (mime: string) => formats[mime] ?? mime;
const size = (bytes: number) =>
  bytes < 1024 ? bytes + ' B' : Math.round(bytes / 1024).toLocaleString() + ' KB';

type Usage = {
  pages: { id: string; title: string; draft: boolean; published: boolean }[];
  more: boolean;
};

function PageUsage({ id }: { id: string }) {
  const [result, setResult] = useState<Usage>();
  const [failed, fail] = useState(false);
  const [attempt, retry] = useState(0);
  useEffect(() => {
    const request = new AbortController();
    fail(false);
    fetch('/api/editor/media/' + encodeURIComponent(id) + '/usage', { signal: request.signal })
      .then((response) => {
        if (!response.ok) throw Error();
        return response.json();
      })
      .then((data) => {
        if (!Array.isArray(data.pages)) throw Error();
        if (!request.signal.aborted) setResult(data);
      })
      .catch(() => {
        if (!request.signal.aborted) fail(true);
      });
    return () => request.abort();
  }, [id, attempt]);

  return (
    <section class="asset-usage" aria-label="Page references">
      <h4>Used on pages</h4>
      {failed ? (
        <p role="alert">
          Couldn’t load references.{' '}
          <button type="button" onClick={() => retry(attempt + 1)}>
            Retry
          </button>
        </p>
      ) : !result ? (
        <p role="status">Checking pages…</p>
      ) : result.pages.length === 0 ? (
        <p>No direct page references found.</p>
      ) : (
        <ul>
          {result.pages.map((page) => (
            <li key={page.id}>
              <a href={'?page=' + encodeURIComponent(page.id)} target="_blank" rel="noopener noreferrer">
                {page.title || 'Untitled page'} <span aria-hidden="true">↗</span>
              </a>
              <small>
                {page.published ? (page.draft ? 'Draft and published' : 'Published only') : 'Draft only'}
              </small>
            </li>
          ))}
        </ul>
      )}
      {result?.more && <p>Showing the first 50 pages.</p>}
    </section>
  );
}

function AssetDetails({ item, close }: { item: MediaItem; close: () => void }) {
  const heading = useRef<HTMLHeadingElement>(null);
  useEffect(() => {
    heading.current?.focus();
  }, [item.id]);
  return (
    <section class="asset-details" aria-label="Image details">
      <header>
        <h3 ref={heading} tabIndex={-1}>
          {item.name}
        </h3>
        <button type="button" class="icon-btn" aria-label="Close details" onClick={close}>
          ×
        </button>
      </header>
      <img class="asset-preview" src={thumbnail(item)} alt={item.alt} />
      <dl>
        <dt>File</dt>
        <dd>
          {format(item.mime)} · {item.width} × {item.height} px · {size(item.bytes)}
        </dd>
        <dt>Alt text</dt>
        <dd>{item.alt || 'No alt text'}</dd>
        <dt>Responsive sizes</dt>
        <dd>
          {item.variants.length
            ? item.variants.map((variant) => variant.width).join(', ') + ' px'
            : 'Full size only'}
        </dd>
      </dl>
      <a href={item.src} download={item.name}>
        Download full-size image
      </a>
      <PageUsage key={item.id} id={item.id} />
    </section>
  );
}

/** Loaded on demand as `assets/media.js`. */
export function MediaPicker({
  onPick,
  onClose,
}: {
  onPick?: (image: PickedImage) => void;
  onClose: () => void;
}) {
  const [items, setItems] = useState<MediaItem[]>([]);
  const [next, setNext] = useState<string | null>(null);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const dialog = useRef<HTMLDialogElement>(null);
  const [selected, select] = useState<MediaItem>();
  const [query, search] = useState('');
  const [type, filter] = useState('');
  const [loading, setLoading] = useState(true);
  const [listFailed, setListFailed] = useState(false);
  const [revision, refresh] = useState(0);
  const [alt, setAlt] = useState('');
  const file = useRef<HTMLInputElement>(null);
  const searchInput = useRef<HTMLInputElement>(null);
  const selectedButton = useRef<HTMLButtonElement | null>(null);
  const request = useRef<AbortController | undefined>(undefined);
  const timer = useRef<number | undefined>(undefined);
  const uploaded = useRef<MediaItem | undefined>(undefined);
  const needle = query.trim();
  const canUpload = globalThis.__gesso?.role !== 'viewer';

  const cancelLoad = () => {
    window.clearTimeout(timer.current);
    request.current?.abort();
  };

  const resetList = () => {
    cancelLoad();
    setItems([]);
    setNext(null);
    setListFailed(false);
    setLoading(true);
    select(undefined);
  };

  const load = async (before?: string) => {
    cancelLoad();
    const controller = new AbortController();
    request.current = controller;
    setLoading(true);
    setListFailed(false);
    try {
      const page = await listMedia({ before, q: needle, mime: type, signal: controller.signal });
      if (controller.signal.aborted) return;
      const recent = !before && !needle && !type ? uploaded.current : undefined;
      setItems((old) => {
        const existing = before ? old : recent ? [recent] : [];
        const ids = new Set(existing.map((item) => item.id));
        return [...existing, ...page.items.filter((item) => !ids.has(item.id))];
      });
      setNext(page.next);
    } catch {
      if (!controller.signal.aborted) setListFailed(true);
    } finally {
      if (!controller.signal.aborted) setLoading(false);
    }
  };

  const changeFilters = (value: string, mime: string) => {
    if (value.trim() !== needle || mime !== type) resetList();
    search(value);
    filter(mime);
  };

  useEffect(() => {
    dialog.current?.showModal();
  }, []);

  useEffect(() => {
    if (needle) timer.current = window.setTimeout(() => void load(), 180);
    else void load();
    return cancelLoad;
  }, [needle, type, revision]);

  const upload = async (e: Event) => {
    e.preventDefault();
    const uploadedFile = file.current?.files?.[0];
    if (!uploadedFile) return setError('Choose an image first.');
    setBusy(true);
    setError('');
    try {
      uploaded.current = await uploadMedia(uploadedFile, alt.trim());
      resetList();
      search('');
      filter('');
      refresh((value) => value + 1);
      setAlt('');
      if (file.current) file.current.value = '';
    } catch (err) {
      setError(message(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <dialog
      class="media-picker asset-library"
      aria-label={onPick ? 'Choose an image' : 'Media library'}
      ref={dialog}
      onClose={onClose}
    >
      <header class="asset-header">
        <h2>{onPick ? 'Choose an image' : 'Media library'}</h2>
        <button
          type="button"
          class="icon-btn"
          aria-label="Close media library"
          onClick={() => dialog.current?.close()}
        >
          ×
        </button>
      </header>
      {canUpload && (
        <form class="media-upload" onSubmit={upload}>
          <input
            ref={file}
            type="file"
            aria-label="Image file"
            accept="image/jpeg,image/png,image/webp,image/gif,image/svg+xml"
            disabled={busy}
          />
          <input
            type="text"
            aria-label="Alt text"
            placeholder="Alt text (optional)"
            maxLength={300}
            value={alt}
            onInput={(e) => setAlt(e.currentTarget.value)}
            disabled={busy}
          />
          <button type="submit" disabled={busy}>
            {busy ? 'Uploading…' : 'Upload'}
          </button>
          {error && (
            <p role="alert" class="load-error">
              {error}
            </p>
          )}
        </form>
      )}
      <div class="asset-toolbar">
        <input
          ref={searchInput}
          type="search"
          maxLength={300}
          aria-label="Search images"
          placeholder="Search images"
          value={query}
          onInput={(e) => changeFilters(e.currentTarget.value, type)}
        />
        <select
          aria-label="Image format"
          value={type}
          onChange={(e) => changeFilters(query, e.currentTarget.value)}
        >
          <option value="">All formats</option>
          {Object.entries(formats).map(([mime, label]) => (
            <option key={mime} value={mime}>
              {label}
            </option>
          ))}
        </select>
        {(query || type) && (
          <button
            type="button"
            class="asset-clear"
            aria-label="Clear image filters"
            onClick={() => {
              searchInput.current?.focus();
              changeFilters('', '');
            }}
          >
            Clear
          </button>
        )}
      </div>
      <div class={selected ? 'asset-body has-details' : 'asset-body'}>
        <div>
          <ul class="media-grid" aria-label="Uploaded images">
            {items.map((item) => (
              <li key={item.id}>
                <button
                  type="button"
                  title={item.name}
                  aria-label={item.name}
                  aria-pressed={onPick ? undefined : selected?.id === item.id}
                  onClick={(e) => {
                    if (onPick) return onPick(toPicked(item));
                    selectedButton.current = e.currentTarget;
                    select(item);
                  }}
                >
                  <img
                    src={thumbnail(item)}
                    alt={item.alt || item.name}
                    loading="lazy"
                    width={item.width}
                    height={item.height}
                  />
                  <span>{item.name}</span>
                  <small>
                    {format(item.mime)} · {item.width} × {item.height}
                  </small>
                </button>
              </li>
            ))}
          </ul>
          {loading ? (
            <p role="status" class="asset-empty">
              Loading images…
            </p>
          ) : (
            !items.length &&
            !listFailed && (
              <p class="asset-empty">
                {needle || type
                  ? 'No images match these filters.'
                  : canUpload
                    ? 'Upload an image to start your library.'
                    : 'No images in the library yet.'}
              </p>
            )
          )}
          {listFailed && (
            <p role="alert" class="asset-empty">
              Couldn’t load images.{' '}
              <button type="button" onClick={() => void load(next ?? undefined)}>
                Try again
              </button>
            </p>
          )}
          {next && !listFailed && (
            <button class="asset-more" type="button" disabled={loading} onClick={() => void load(next)}>
              Load more
            </button>
          )}
        </div>
        {selected && (
          <AssetDetails
            item={selected}
            close={() => {
              select(undefined);
              selectedButton.current?.focus();
            }}
          />
        )}
      </div>
    </dialog>
  );
}
