import { useEffect, useLayoutEffect, useRef, useState } from 'preact/hooks';
import { withApproval } from '../pages/approvals';
import { can } from '../state/role';
import { useFieldErrors } from '../ui/fieldErrors';
import { useUnsaved, useUnsavedInside } from '../ui/unsaved';
import {
  deleteMedia,
  describeMedia,
  listMedia,
  MediaInUseError,
  replaceDraftMedia,
  thumbnail,
  toPicked,
  uploadMedia,
  type MediaItem,
  type PickedImage,
} from './api';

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
  /** Uses outside the pages, such as an item or the site header. */
  places: { kind: string; id: string; name: string; draft: boolean; published: boolean; trashed: boolean }[];
  /** Pages and items with a saved version that shows the file. */
  versions: number;
  more: boolean;
};

const shownIn = (use: { draft: boolean; published: boolean }) =>
  use.published ? (use.draft ? 'Draft and published' : 'Published only') : 'Draft only';

function PageUsage({ id, replace }: { id: string; replace?: () => void }) {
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
        if (!Array.isArray(data.pages) || !Array.isArray(data.places)) throw Error();
        if (!request.signal.aborted) setResult(data);
      })
      .catch(() => {
        if (!request.signal.aborted) fail(true);
      });
    return () => request.abort();
  }, [id, attempt]);

  const inDrafts =
    !!result && [...result.pages, ...result.places.filter((place) => place.kind === 'item')].some((use) => use.draft);
  return (
    <section class="asset-usage" aria-label="Where it is used">
      <h4>Used in</h4>
      {failed ? (
        <p role="alert">
          Couldn’t check where it is used.{' '}
          <button type="button" onClick={() => retry(attempt + 1)}>
            Retry
          </button>
        </p>
      ) : !result ? (
        <p role="status">Checking…</p>
      ) : result.pages.length + result.places.length === 0 ? (
        <p>Not used anywhere.</p>
      ) : (
        <ul>
          {result.pages.map((page) => (
            <li key={page.id}>
              <a href={'?page=' + encodeURIComponent(page.id)} target="_blank" rel="noopener noreferrer">
                {page.title || 'Untitled page'} <span aria-hidden="true">↗</span>
              </a>
              <small>{shownIn(page)}</small>
            </li>
          ))}
          {result.places.map((place) => {
            const name = place.name.charAt(0).toUpperCase() + place.name.slice(1);
            const item = place.kind === 'item';
            return (
              <li key={place.kind + place.id + place.name}>
                {item && !place.trashed ? (
                  <a href={'?item=' + encodeURIComponent(place.id)} target="_blank" rel="noopener noreferrer">
                    {name} <span aria-hidden="true">↗</span>
                  </a>
                ) : (
                  name
                )}
                <small>{item ? shownIn(place) : place.published ? 'On the live site' : 'Not on the live site'}</small>
              </li>
            );
          })}
        </ul>
      )}
      {result?.more && <p>Showing the first 50 of each kind.</p>}
      {!!result?.versions && (
        <p>
          Also in saved versions of {result.versions} {result.versions === 1 ? 'page or item' : 'pages or items'}.
          Restoring one of them needs this file.
        </p>
      )}
      {replace && result && (result.more || inDrafts) && (
        <button class="asset-action" type="button" onClick={replace}>Replace in drafts</button>
      )}
    </section>
  );
}

/** The words for people who do not see the image, which can still change after the upload. */
function AltText({ item, draft, write, saved }: {
  item: MediaItem;
  draft: string;
  write: (alt: string) => void;
  saved: (item: MediaItem) => void;
}) {
  const [busy, wait] = useState(false);
  const errors = useFieldErrors();
  const changed = draft.trim() !== item.alt;
  async function save(event: Event) {
    event.preventDefault();
    if (busy || !changed) return;
    wait(true);
    errors.clear();
    try {
      const done = await withApproval('edit', null, (extra) => describeMedia(item.id, draft.trim(), extra));
      if (done) saved(done.value);
    } catch (cause) {
      errors.fail(cause);
    } finally {
      wait(false);
    }
  }
  return (
    <form class="asset-alt" onSubmit={save}>
      <label>
        Alt text<span class="sr-only"> of {item.name}</span>
        <textarea
          rows={3}
          maxLength={300}
          value={draft}
          disabled={busy}
          placeholder="Say what the image shows"
          onInput={(event) => write(event.currentTarget.value)}
          {...errors.at('alt', 'asset-alt-hint')}
        />
      </label>
      {errors.note('alt')}
      <small id="asset-alt-hint">Pages that gave this image a text of their own keep it.</small>
      {errors.rest()}
      <button class="asset-action" type="submit" disabled={busy || !changed}>
        {busy ? 'Saving…' : 'Save alt text'}
      </button>
    </form>
  );
}

function AssetDetails({
  item,
  alt,
  close,
  replace,
  revision,
  onDelete,
  deleting,
  warning,
}: {
  item: MediaItem;
  /** For people who may edit. */
  alt?: { draft: string; write: (alt: string) => void; saved: (item: MediaItem) => void };
  close: () => void;
  replace?: () => void;
  revision: number;
  onDelete?: (force: boolean) => void;
  deleting?: boolean;
  warning?: string;
}) {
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
        {!alt && <>
          <dt>Alt text</dt>
          <dd>{item.alt || 'No alt text'}</dd>
        </>}
        <dt>Responsive sizes</dt>
        <dd>
          {item.variants.length
            ? item.variants.map((variant) => variant.width).join(', ') + ' px'
            : 'Full size only'}
        </dd>
      </dl>
      {alt && <AltText key={item.id} item={item} {...alt} />}
      <a href={item.src} download={item.name}>
        Download full-size image
      </a>
      {onDelete && (
        <div class="asset-actions">
          {warning && (
            <p role="alert">
              {warning}{' '}
              <button
                class="asset-action"
                type="button"
                disabled={deleting}
                onClick={() => onDelete(true)}
              >
                Delete anyway
              </button>
            </p>
          )}
          <button
            class="asset-action"
            type="button"
            disabled={deleting}
            aria-label={`Delete ${item.name}`}
            onClick={() => onDelete(false)}
          >
            {deleting ? 'Deleting…' : 'Delete'}
          </button>
        </div>
      )}
      <PageUsage key={item.id + '-' + revision} id={item.id} replace={replace} />
    </section>
  );
}

/** Loaded on demand as `assets/media.js`. */
export function MediaPicker({
  onPick,
  onClose,
  chosen,
}: {
  onPick?: (image: PickedImage, item: MediaItem) => void;
  onClose: () => void;
  /** Ids of several images that are picked one by one while the library stays open. */
  chosen?: string[];
}) {
  const [items, setItems] = useState<MediaItem[]>([]);
  const [next, setNext] = useState<string | null>(null);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const dialog = useRef<HTMLDialogElement>(null);
  const [selected, select] = useState<MediaItem>();
  const [query, search] = useState('');
  const [type, filter] = useState('');
  const [unused, setUnused] = useState(false);
  const [source, setSource] = useState<MediaItem>();
  const [replacement, setReplacement] = useState<MediaItem>();
  const [replacing, setReplacing] = useState(false);
  const [replaceError, setReplaceError] = useState('');
  const [notice, setNotice] = useState('');
  const [warning, setWarning] = useState('');
  const [loading, setLoading] = useState(true);
  const [listFailed, setListFailed] = useState(false);
  const [revision, refresh] = useState(0);
  const [alt, setAlt] = useState('');
  const [fileName, setFileName] = useState('');
  const file = useRef<HTMLInputElement>(null);
  const searchInput = useRef<HTMLInputElement>(null);
  const selectedButton = useRef<HTMLButtonElement | null>(null);
  const request = useRef<AbortController | undefined>(undefined);
  const timer = useRef<number | undefined>(undefined);
  const uploaded = useRef<MediaItem | undefined>(undefined);
  const needle = query.trim();
  const title = chosen ? 'Choose images' : onPick ? 'Choose an image' : 'Media library';
  const canUpload = can('edit');
  const canDelete = can('delete');
  useUnsaved(!!alt.trim() || !!fileName);
  const { mayClose } = useUnsavedInside();
  const [description, describe] = useState('');
  const details = useUnsaved(!!selected && description.trim() !== selected.alt);
  /** Show one image, or none, unless that would lose what was typed about the present one. */
  const choose = (item?: MediaItem): boolean => {
    if (!details.mayClose()) return false;
    select(item);
    describe(item?.alt ?? '');
    return true;
  };
  const leaving = useRef(false);
  const dismiss = () => {
    if (replacing || !mayClose()) return;
    leaving.current = true;
    dialog.current?.close();
  };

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
      const page = await listMedia({ before, q: needle, mime: type, unused, signal: controller.signal });
      if (controller.signal.aborted) return;
      const recent = !before && !needle && !type && !unused ? uploaded.current : undefined;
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
    if (value.trim() !== needle || mime !== type) {
      if (!details.mayClose()) return;
      resetList();
    }
    search(value);
    filter(mime);
  };

  useLayoutEffect(() => {
    const open = dialog.current!;
    open.showModal();
    // Closed, and not only removed, it gives the focus back.
    return () => open.close();
  }, []);

  useEffect(() => {
    setWarning('');
  }, [selected?.id]);

  useEffect(() => {
    if (needle) timer.current = window.setTimeout(() => void load(), 180);
    else void load();
    return cancelLoad;
  }, [needle, type, unused, revision]);

  const upload = async (e: Event) => {
    e.preventDefault();
    const uploadedFile = file.current?.files?.[0];
    if (!uploadedFile) return setError('Choose an image first.');
    if (!details.mayClose()) return;
    setBusy(true);
    setError('');
    try {
      uploaded.current = await uploadMedia(uploadedFile, alt.trim());
      resetList();
      search('');
      filter('');
      setUnused(false);
      refresh((value) => value + 1);
      setAlt('');
      if (file.current) file.current.value = '';
      setFileName('');
    } catch (err) {
      setError(message(err));
    } finally {
      setBusy(false);
    }
  };

  const startReplacement = (item: MediaItem) => {
    if (!details.mayClose()) return;
    describe(item.alt);
    setSource(item);
    setNotice('');
    changeFilters('', '');
    if (unused) {
      resetList();
      setUnused(false);
    }
    searchInput.current?.focus();
  };

  const cancelReplacement = () => {
    select(source);
    setSource(undefined);
    setReplacement(undefined);
    setReplaceError('');
  };

  const remove = async (item: MediaItem, force: boolean) => {
    setBusy(true);
    setError('');
    setWarning('');
    try {
      const siteId = globalThis.__gesso?.store.getState().page?.siteId;
      const change = siteId ? { siteId, kind: 'media.delete' as const, targetId: item.id } : null;
      const done = await withApproval('delete', change, (extra) =>
        deleteMedia(item.id, document.cookie, fetch, force, extra),
      );
      if (!done) return;
      setItems((old) => old.filter((x) => x.id !== item.id));
      if (selected?.id === item.id) select(undefined);
      setNotice(`Deleted ${item.name}.`);
    } catch (err) {
      if (err instanceof MediaInUseError && !force) {
        setWarning(err.message);
      } else {
        setError(message(err));
      }
    } finally {
      setBusy(false);
    }
  };

  const applyReplacement = async () => {
    if (!source || !replacement || replacing) return;
    setReplacing(true);
    setReplaceError('');
    const host = globalThis.__gesso;
    let reloading = false;
    try {
      if (!host) throw new Error('The editor is unavailable. Reload and try again.');
      await host.flushPersist();
      const saveError = host.saveError();
      if (saveError) throw new Error(saveError);
      const result = await replaceDraftMedia(source.id, replacement.id);
      const active = host.store.getState().page;
      if (active && result.pageIds.includes(active.id)) {
        try {
          const response = await fetch('/api/editor/pages/' + encodeURIComponent(active.id));
          if (!response.ok) throw new Error();
          const page: unknown = await response.json();
          if (!host.isRecord(page) || page.id !== active.id || !host.replacePage(page)) throw new Error();
        } catch {
          // Keep a stale canvas from saving over the committed replacement.
          reloading = true;
          window.location.reload();
          return;
        }
      }
      cancelReplacement();
      refresh((value) => value + 1);
      setNotice(result.draftsUpdated
        ? `Updated ${result.referencesUpdated} image references across ${result.draftsUpdated} ${result.draftsUpdated === 1 ? 'draft' : 'drafts'}.`
        : 'No saved drafts still reference this image.');
    } catch (err) {
      setReplaceError(message(err));
    } finally {
      if (!reloading) setReplacing(false);
    }
  };

  return (
    <dialog
      class="media-picker asset-library"
      aria-label={title}
      ref={dialog}
      onClose={() => {
        if (!dialog.current) return;
        if (leaving.current) return onClose();
        // Escape pressed twice closes it without asking.
        dialog.current.showModal();
        dismiss();
      }}
      onKeyDown={(event) => event.stopPropagation()}
      onCancel={(e) => { e.preventDefault(); dismiss(); }}
    >
      <header class="asset-header">
        <h2>{title}</h2>
        <button
          type="button"
          class={chosen ? 'asset-action' : 'icon-btn'}
          aria-label={chosen ? undefined : 'Close media library'}
          disabled={replacing}
          onClick={dismiss}
        >
          {chosen ? 'Done' : '×'}
        </button>
      </header>
      {canUpload && !source && (
        <form class="media-upload" onSubmit={upload}>
          <input
            ref={file}
            class="sr-only"
            type="file"
            aria-label="Image file"
            accept="image/jpeg,image/png,image/webp,image/gif,image/svg+xml"
            disabled={busy}
            onChange={() => setFileName(file.current?.files?.[0]?.name ?? '')}
          />
          <button type="button" class="file-pick" disabled={busy} onClick={() => file.current?.click()}>
            {fileName || 'Choose image'}
          </button>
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
      {notice && <p class="asset-notice" role="status">{notice}</p>}
      {source && (
        <section class="asset-replace" aria-label="Replace image in drafts">
          <h3>Replace {source.name} in drafts</h3>
          <p>{replacement ? <>Use <strong>{replacement.name}</strong> in all saved drafts. This cancels any scheduled publishes for affected drafts. Published pages keep their current images.</>
            : 'Choose another image from the library.'}</p>
          {replaceError && <p role="alert">{replaceError}</p>}
          <div class="asset-actions">
            <button class="asset-action" type="button" disabled={replacing} onClick={cancelReplacement}>Cancel replacement</button>
            {replacement && <button class="asset-action asset-confirm" type="button" disabled={replacing} onClick={() => void applyReplacement()}>
              {replacing ? 'Replacing…' : 'Confirm replacement'}
            </button>}
          </div>
        </section>
      )}
      <fieldset class="asset-toolbar" disabled={replacing}>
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
        {!onPick && !source && (
          <button class="asset-action" type="button" aria-pressed={unused} onClick={() => {
            if (!details.mayClose()) return;
            resetList();
            setUnused(!unused);
          }}>Unused only</button>
        )}
        {(query || type || unused) && (
          <button
            type="button"
            class="asset-clear"
            aria-label="Clear image filters"
            onClick={() => {
              searchInput.current?.focus();
              changeFilters('', '');
              if (unused) resetList();
              setUnused(false);
            }}
          >
            Clear
          </button>
        )}
      </fieldset>
      <div class={selected && !source ? 'asset-body has-details' : 'asset-body'}>
        <div>
          <ul class="media-grid" aria-label="Uploaded images">
            {items.filter((item) => item.id !== source?.id).map((item) => (
              <li key={item.id}>
                <button
                  type="button"
                  title={item.name}
                  aria-label={item.name}
                  disabled={replacing}
                  aria-pressed={onPick ? chosen?.includes(item.id) : (source ? replacement : selected)?.id === item.id}
                  onClick={(e) => {
                    if (onPick) return onPick(toPicked(item), item);
                    if (source) {
                      setReplacement(item);
                      setReplaceError('');
                      return;
                    }
                    if (choose(item)) selectedButton.current = e.currentTarget;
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
            !items.some((item) => item.id !== source?.id) &&
            !listFailed && (
              <p class="asset-empty">
                {source ? 'No other images found.' : needle || type || unused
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
            <button class="asset-more" type="button" disabled={loading || replacing} onClick={() => void load(next)}>
              Load more
            </button>
          )}
        </div>
        {selected && !source && (
          <AssetDetails
            item={selected}
            alt={canUpload ? {
              draft: description,
              write: describe,
              saved: (item) => {
                setItems((old) => old.map((other) => (other.id === item.id ? item : other)));
                select(item);
                describe(item.alt);
                setNotice(`Saved the alt text of ${item.name}.`);
              },
            } : undefined}
            revision={revision}
            replace={canUpload ? () => startReplacement(selected) : undefined}
            onDelete={canDelete ? (force) => void remove(selected, force) : undefined}
            deleting={busy}
            warning={warning}
            close={() => {
              if (!choose()) return;
              setWarning('');
              selectedButton.current?.focus();
            }}
          />
        )}
      </div>
    </dialog>
  );
}
