import { useEffect, useLayoutEffect, useRef, useState } from 'preact/hooks';
import { withApproval } from '../pages/approvals';
import { can } from '../state/role';
import { useUnsaved, useUnsavedInside } from '../ui/unsaved';
import { deleteMedia, listMedia, MediaInUseError, replaceDraftMedia, toPicked, type MediaItem, type MediaLimits, type PickedImage } from './api';
import { accepts, formatName, formatsOf, KINDS, kindOfFile, lengthOf, sizeOf, type MediaKind } from './formats';
import type { Leave, MediaDetails } from './MediaDetails';
import { Thumb } from './Thumb';
import { UploadList, useUploads } from './uploads';
import './media.css';

const message = (error: unknown) => (error instanceof Error ? error.message : 'Something went wrong.');

/** [filter, one, several] */
const WORDS: Record<MediaKind | 'any', [string, string, string]> = {
  any: ['All', 'a file', 'files'],
  image: ['Images', 'an image', 'images'],
  video: ['Videos', 'a video', 'videos'],
  audio: ['Audio', 'a recording', 'recordings'],
  document: ['Documents', 'a document', 'documents'],
};

const factsOf = (item: MediaItem) =>
  [
    formatName(item.mime),
    item.kind === 'image' ? `${item.width} × ${item.height}` : item.durationMs === null ? sizeOf(item.bytes) : lengthOf(item.durationMs),
  ].join(' · ');

export interface MediaPickerProps {
  /** Choose one image, in the shape that image blocks use. */
  onPick?: (image: PickedImage, item: MediaItem) => void;
  /** Choose one file of any kind, or of `kind`. */
  onChoose?: (file: MediaItem) => void;
  kind?: MediaKind;
  onClose: () => void;
  /** Ids of several images that are picked one by one while the library stays open. */
  chosen?: string[];
}

/** Loaded on demand as `assets/media.js`. */
export function MediaPicker({ onPick, onChoose, kind: only = onPick && 'image', onClose, chosen }: MediaPickerProps) {
  const pick = onPick ? (item: MediaItem) => onPick(toPicked(item), item) : onChoose;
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
  const [kind, setKind] = useState<MediaKind | undefined>(only);
  const [limits, setLimits] = useState<MediaLimits>();
  const [Details, setDetails] = useState<typeof MediaDetails>();
  /** Chosen, but not sent yet. */
  const [files, setFiles] = useState<File[]>([]);
  const [alt, setAlt] = useState('');
  const [over, setOver] = useState(false);
  const file = useRef<HTMLInputElement>(null);
  const searchInput = useRef<HTMLInputElement>(null);
  const selectedButton = useRef<HTMLButtonElement | null>(null);
  const request = useRef<AbortController | undefined>(undefined);
  const timer = useRef<number | undefined>(undefined);
  const uploaded = useRef<MediaItem[]>([]);
  /** Since the last press of Upload. */
  const sent = useRef(0);
  const needle = query.trim();
  const canUpload = can('edit');
  const canDelete = can('delete');
  const uploads = useUploads(limits, (item) => {
    uploaded.current = [item, ...uploaded.current.filter((other) => other.id !== item.id)];
    if (!shown || shown === item.kind) setItems((old) => [item, ...old.filter((other) => other.id !== item.id)]);
    sent.current += 1;
    setNotice(`Uploaded ${sent.current === 1 ? item.name : `${sent.current} files`}.`);
  });
  useUnsaved(files.length > 0);
  useUnsaved(uploads.busy, 'Leave now? Uploads that are still running will stop.');
  const { mayClose } = useUnsavedInside();
  const leave: Leave = useRef([]);
  const mayChoose = () => leave.current.every((ask) => ask());
  /** What the list is limited to. A replacement has to be of the same kind. */
  const shown = source?.kind ?? kind;
  const [, one, several] = WORDS[shown ?? 'any'];
  /** Show one file, or none, unless that would lose what was typed about the present one. */
  const choose = (item?: MediaItem): boolean => {
    if (!mayChoose()) return false;
    select(item);
    if (item && !Details) {
      const url = './mediaDetails.js';
      void (import.meta.env.DEV ? import('./MediaDetails') : import(/* @vite-ignore */ url)).then(
        (mod: typeof import('./MediaDetails')) => setDetails(() => mod.MediaDetails),
        () => setError('The details could not be loaded. Reload the page and try again.'),
      );
    }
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
      const page = await listMedia({ before, q: needle, kind: shown, mime: type, unused, signal: controller.signal });
      if (controller.signal.aborted) return;
      setLimits(page.limits);
      const recent = needle || type || unused ? [] : uploaded.current.filter((item) => !shown || item.kind === shown);
      setItems((old) => {
        const existing = before ? old : recent;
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

  const changeFilters = (next: { query?: string; type?: string; kind?: MediaKind | 'any'; unused?: boolean }): boolean => {
    const wanted = next.kind ? (next.kind === 'any' ? undefined : next.kind) : kind;
    const mime = wanted === kind ? next.type ?? type : '';
    const text = next.query ?? query;
    const idle = next.unused ?? unused;
    if (text.trim() !== needle || mime !== type || wanted !== kind || idle !== unused) {
      if (!mayChoose()) return false;
      resetList();
    }
    search(text);
    filter(mime);
    setKind(wanted);
    setUnused(idle);
    return true;
  };
  const showAll = () => changeFilters({ query: '', type: '', unused: false });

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
  }, [needle, type, shown, unused, revision]);

  const take = (list: FileList | null | undefined) => {
    const chosen = [...(list ?? [])];
    setError('');
    setNotice('');
    if (!chosen.length) return;
    const wrong = only && chosen.find((other) => kindOfFile(other) !== only);
    if (wrong) return setError(`${wrong.name} is not ${WORDS[only][1]}.`);
    setFiles(chosen);
  };
  const upload = (e: Event) => {
    e.preventDefault();
    if (!files.length) return setError(`Choose ${one} first.`);
    // A new file shows up in the list, whatever that is limited to now.
    const kinds = new Set(files.map(kindOfFile));
    const open = !only && kind && (kinds.size > 1 || !kinds.has(kind)) ? 'any' as const : undefined;
    if (!changeFilters({ query: '', type: '', unused: false, kind: open })) return;
    if (!uploads.busy) sent.current = 0;
    uploads.add(files, files.length === 1 ? alt.trim() : '');
    setFiles([]);
    setAlt('');
    if (file.current) file.current.value = '';
  };

  const startReplacement = (item: MediaItem) => {
    if (!showAll()) return;
    setSource(item);
    setNotice('');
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
      uploaded.current = uploaded.current.filter((x) => x.id !== item.id);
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
        ? `Updated ${result.referencesUpdated} ${result.referencesUpdated === 1 ? 'reference' : 'references'} across ${result.draftsUpdated} ${result.draftsUpdated === 1 ? 'draft' : 'drafts'}.`
        : 'No saved drafts still use this file.');
    } catch (err) {
      setReplaceError(message(err));
    } finally {
      if (!reloading) setReplacing(false);
    }
  };

  const title = chosen ? 'Choose images' : pick ? `Choose ${WORDS[only ?? 'any'][1]}` : 'Media library';
  const filtered = !!(needle || type || unused);
  const list = items.filter((item) => item.id !== source?.id);
  return (
    <dialog
      class={over ? 'media-picker asset-library is-over' : 'media-picker asset-library'}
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
      onDragOver={(event) => {
        if (!canUpload || source || !event.dataTransfer?.types.includes('Files')) return;
        event.preventDefault();
        setOver(true);
      }}
      onDragLeave={(event) => {
        if (!(event.relatedTarget instanceof Node) || !dialog.current?.contains(event.relatedTarget)) setOver(false);
      }}
      onDrop={(event) => {
        if (!over) return;
        event.preventDefault();
        setOver(false);
        take(event.dataTransfer?.files);
      }}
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
            multiple
            tabIndex={-1}
            aria-label="Files to upload"
            accept={accepts(only)}
            onChange={() => take(file.current?.files)}
          />
          <button type="button" class="file-pick" onClick={() => file.current?.click()}>
            {files.length === 0 ? `Choose ${several} or drop them here` : files.length === 1 ? files[0].name : `${files.length} files`}
          </button>
          {files.length === 1 && kindOfFile(files[0]) === 'image' && (
            <input
              type="text"
              aria-label="Alt text"
              placeholder="Alt text (optional)"
              maxLength={300}
              value={alt}
              onInput={(e) => setAlt(e.currentTarget.value)}
            />
          )}
          <button type="submit">Upload</button>
          {limits && !files.length && (
            <small>
              {only
                ? `Up to ${sizeOf(limits[only])} each.`
                : `Images up to ${sizeOf(limits.image)}, documents up to ${sizeOf(limits.document)}, audio and video up to ${sizeOf(limits.video)}.`}
            </small>
          )}
        </form>
      )}
      <UploadList uploads={uploads} />
      {error && <p role="alert" class="load-error">{error}</p>}
      {notice && <p class="asset-notice" role="status">{notice}</p>}
      {source && (
        <section class="asset-replace" aria-label={`Replace ${one} in drafts`}>
          <h3>Replace {source.name} in drafts</h3>
          <p>{replacement ? <>Use <strong>{replacement.name}</strong> in all saved drafts. This cancels any scheduled publishes for affected drafts. Published pages keep the current file.</>
            : `Choose another of the ${several} in the library.`}</p>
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
        {!only && !source && (
          <div class="asset-kinds" role="group" aria-label="Kind of file">
            {(['any', ...KINDS] as const).map((choice) => (
              <button key={choice} type="button" aria-pressed={(kind ?? 'any') === choice} onClick={() => changeFilters({ kind: choice })}>
                {WORDS[choice][0]}
              </button>
            ))}
          </div>
        )}
        <input
          ref={searchInput}
          type="search"
          maxLength={300}
          aria-label={`Search ${several}`}
          placeholder={`Search ${several}`}
          value={query}
          onInput={(e) => changeFilters({ query: e.currentTarget.value })}
        />
        <select
          aria-label={shown === 'image' ? 'Image format' : 'File format'}
          value={type}
          onChange={(e) => changeFilters({ type: e.currentTarget.value })}
        >
          <option value="">All formats</option>
          {formatsOf(shown).map(([mime, label]) => (
            <option key={mime} value={mime}>
              {label}
            </option>
          ))}
        </select>
        {!pick && !source && (
          <button class="asset-action" type="button" aria-pressed={unused} onClick={() => changeFilters({ unused: !unused })}>Unused only</button>
        )}
        {(query || type || unused) && (
          <button
            type="button"
            class="asset-clear"
            aria-label="Clear filters"
            onClick={() => {
              searchInput.current?.focus();
              showAll();
            }}
          >
            Clear
          </button>
        )}
      </fieldset>
      <div class={selected && !source ? 'asset-body has-details' : 'asset-body'}>
        <div>
          <ul class="media-grid" aria-label={`Uploaded ${several}`}>
            {list.map((item) => (
              <li key={item.id}>
                <button
                  type="button"
                  title={item.name}
                  aria-label={item.name}
                  disabled={replacing}
                  aria-pressed={pick ? chosen?.includes(item.id) : (source ? replacement : selected)?.id === item.id}
                  onClick={(e) => {
                    if (pick) return pick(item);
                    if (source) {
                      setReplacement(item);
                      setReplaceError('');
                      return;
                    }
                    if (choose(item)) selectedButton.current = e.currentTarget;
                  }}
                >
                  <Thumb item={item} />
                  <span>{item.name}</span>
                  <small>{factsOf(item)}</small>
                </button>
              </li>
            ))}
          </ul>
          {loading ? (
            <p role="status" class="asset-empty">
              Loading {several}…
            </p>
          ) : (
            !list.length &&
            !listFailed && (
              <p class="asset-empty">
                {source ? `No other ${several} found.` : filtered
                  ? `No ${several} match these filters.`
                  : canUpload
                    ? `Upload ${one} to ${shown ? 'see it here' : 'start your library'}.`
                    : `No ${several} in the library yet.`}
              </p>
            )
          )}
          {listFailed && (
            <p role="alert" class="asset-empty">
              Couldn’t load the {several}.{' '}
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
        {selected && !source && (Details ? (
          <Details
            item={selected}
            leave={leave}
            saved={canUpload ? (item) => {
              setItems((old) => old.map((other) => (other.id === item.id ? item : other)));
              uploaded.current = uploaded.current.map((other) => (other.id === item.id ? item : other));
              select(item);
              setNotice(`Saved ${item.name}.`);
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
        ) : (
          <section class="asset-details" role="status">Loading…</section>
        ))}
      </div>
    </dialog>
  );
}
