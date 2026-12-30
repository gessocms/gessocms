import { messageOf } from '../api/message';
import { useEffect, useLayoutEffect, useRef, useState } from 'preact/hooks';
import { withApproval } from '../pages/approvals';
import { asked as toAsk } from './asked';
import { can } from '../state/role';
import { tabUrl } from '../pages/settingsTabs';
import { Button, Close } from '../ui/controls';
import { stay, useSearch } from '../ui/route';
import { useUnsaved, useUnsavedInside } from '../ui/unsaved';
import { deleteMedia, getMedia, listMedia, MediaInUseError, replaceDraftMedia, toPicked, type MediaItem, type MediaLimits, type PickedImage } from './api';
import { accepts, formatName, formatsOf, KINDS, kindOfFile, lengthOf, sizeOf, type MediaKind } from './formats';
import type { Leave, MediaDetails } from './MediaDetails';
import { Thumb } from './Thumb';
import { UploadList, useUploads } from './uploads';
import './media.css';
import { LoadError, Problem } from '../ui/loaded';
import { Skeleton } from '../ui/kit';
import { t } from '../words';


/** [filter, one, several] */
const WORDS: Record<MediaKind | 'any', [string, string, string]> = {
  any: [t('media.MediaPicker.all'), t('media.MediaPicker.a_file'), t('media.MediaPicker.files_2')],
  image: [t('media.MediaPicker.images'), t('media.MediaPicker.an_image'), t('media.MediaPicker.images_2')],
  video: [t('media.MediaPicker.videos'), t('media.MediaPicker.a_video'), t('media.MediaPicker.videos_2')],
  audio: [t('media.MediaPicker.audio'), t('media.MediaPicker.a_recording'), t('media.MediaPicker.recordings_2')],
  document: [t('media.MediaPicker.documents'), t('media.MediaPicker.a_document'), t('media.MediaPicker.documents_2')],
};

const FROM_HERE: Record<MediaKind | 'any', string> = {
  any: t('media.MediaPicker.choose_files'), image: t('media.MediaPicker.choose_images_here'), video: t('media.MediaPicker.choose_videos'),
  audio: t('media.MediaPicker.choose_recordings'), document: t('media.MediaPicker.choose_documents'),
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
  /** A screen of the workspace, not a window above one. */
  inline?: boolean;
}

/** Loaded on demand as `assets/media.js`. */
export function MediaPicker({ onPick, onChoose, kind: only = onPick && 'image', onClose, chosen, inline }: MediaPickerProps) {
  const Box = (inline ? 'section' : 'dialog') as 'dialog';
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
  // The public demo takes nothing else.
  const takes = only ?? (limits?.document === 0 ? 'image' : undefined);
  const [space, setSpace] = useState<{ used: number; limit: number }>();
  const [Details, setDetails] = useState<typeof MediaDetails>();
  const [over, setOver] = useState(false);
  const file = useRef<HTMLInputElement>(null);
  const searchInput = useRef<HTMLInputElement>(null);
  const selectedButton = useRef<HTMLButtonElement | null>(null);
  const request = useRef<AbortController | undefined>(undefined);
  const timer = useRef<number | undefined>(undefined);
  const uploaded = useRef<MediaItem[]>([]);
  /** Since files were last chosen. */
  const sent = useRef(0);
  const alone = useRef(false);
  /** The last file that was shown. */
  const found = useRef('');
  const needle = query.trim();
  /** As a screen of its own, the address says which file is open. */
  const address = useSearch();
  const asked = inline ? new URLSearchParams(address).get('file') : null;
  const canUpload = can('edit') && (limits === undefined || limits.image > 0);
  const canDelete = can('delete');
  const uploads = useUploads(limits, (item) => {
    uploaded.current = [item, ...uploaded.current.filter((other) => other.id !== item.id)];
    if (!shown || shown === item.kind) setItems((old) => [item, ...old.filter((other) => other.id !== item.id)]);
    sent.current += 1;
    // What was sent to be used is used. Several go one after the other into a choice of several.
    if (pick && !chosen) return pick(item);
    if (pick && !chosen!.includes(item.id)) pick(item);
    // In the library itself its description is asked for beside it.
    if (!pick && alone.current) choose(item);
    setNotice(t('media.MediaPicker.uploaded_2', { value: sent.current === 1 ? item.name : t('media.MediaPicker.files', { n: sent.current }) }));
  });
  useUnsaved(uploads.busy, t('media.MediaPicker.leave_now_uploads_that_are'));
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
        () => setError(t('media.MediaPicker.the_details_could_not_be')),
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
      setSpace(page.space);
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
    if (inline) return;
    const open = dialog.current!;
    open.showModal();
    // Closed, and not only removed, it gives the focus back.
    return () => open.close();
  }, []);

  useEffect(() => {
    setWarning('');
    if (selected) found.current = selected.id;
    if (selected && inline) stay(`${tabUrl('Media')}&file=${encodeURIComponent(selected.id)}`);
    else if (asked && found.current === asked) stay(tabUrl('Media'));
  }, [selected?.id]);
  useEffect(() => {
    if (!asked || asked === selected?.id) return;
    const stop = new AbortController();
    getMedia(asked, stop.signal).then(
      (item) => {
        if (stop.signal.aborted) return;
        if (!item) return setError(t('media.MediaPicker.this_file_is_gone'));
        // It may be further down than the list has loaded.
        uploaded.current = [item, ...uploaded.current.filter((other) => other.id !== item.id)];
        setItems((old) => [item, ...old.filter((other) => other.id !== item.id)]);
        choose(item);
      },
      (cause) => stop.signal.aborted || setError(messageOf(cause)),
    );
    return () => stop.abort();
  }, [asked]);

  useEffect(() => {
    if (needle) timer.current = window.setTimeout(() => void load(), 180);
    else void load();
    return cancelLoad;
  }, [needle, type, shown, unused, revision]);

  /** Send files at once. Nobody has to press a second button for it. */
  const take = (list: FileList | null | undefined) => {
    const given = [...(list ?? [])];
    setError('');
    setNotice('');
    if (!given.length) return;
    const wrong = takes && given.find((other) => kindOfFile(other) !== takes);
    if (wrong) return setError(t('media.MediaPicker.is_not', { name: wrong.name, WORDS: WORDS[takes][1] }));
    const files = pick && !chosen ? given.slice(0, 1) : given;
    // A new file shows up in the list, whatever that is limited to now.
    const kinds = new Set(files.map(kindOfFile));
    const open = !only && kind && (kinds.size > 1 || !kinds.has(kind)) ? 'any' as const : undefined;
    if (!changeFilters({ query: '', type: '', unused: false, kind: open })) return;
    if (!uploads.busy) sent.current = 0;
    alone.current = files.length === 1 && !uploads.busy;
    uploads.add(files);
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
      const done = await withApproval('delete', await toAsk('media.delete', item.id), (extra) =>
        deleteMedia(item.id, document.cookie, fetch, force, extra),
      );
      if (!done) return;
      setItems((old) => old.filter((x) => x.id !== item.id));
      uploaded.current = uploaded.current.filter((x) => x.id !== item.id);
      if (selected?.id === item.id) select(undefined);
      setNotice(t('media.MediaPicker.deleted', { name: item.name }));
    } catch (err) {
      if (err instanceof MediaInUseError && !force) {
        setWarning(err.message);
      } else {
        setError(messageOf(err));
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
      if (!host) throw new Error(t('media.MediaPicker.the_editor_is_unavailable_reload'));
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
        ? t('media.MediaPicker.updated_across', { referencesUpdated: result.referencesUpdated, value: result.referencesUpdated === 1 ? t('media.MediaPicker.reference') : t('media.MediaPicker.references'), draftsUpdated: result.draftsUpdated, value2: result.draftsUpdated === 1 ? t('media.MediaPicker.draft') : t('media.MediaPicker.drafts') })
        : t('media.MediaPicker.no_saved_drafts_still_use'));
    } catch (err) {
      setReplaceError(messageOf(err));
    } finally {
      if (!reloading) setReplacing(false);
    }
  };

  const title = chosen ? t('media.MediaPicker.choose_images') : pick ? t('media.MediaPicker.choose', { WORDS: WORDS[only ?? 'any'][1] }) : t('media.MediaPicker.media_library');
  const filtered = !!(needle || type || unused);
  const list = items.filter((item) => item.id !== source?.id);
  return (
    <Box
      class={`media-picker asset-library${over ? ' is-over' : ''}${inline ? ' asset-library--screen' : ''}`}
      aria-label={title}
      ref={dialog}
      onClose={() => {
        if (!dialog.current) return;
        if (leaving.current) return onClose();
        // Escape pressed twice closes it without asking.
        dialog.current.showModal();
        dismiss();
      }}
      onKeyDown={(event) => inline || event.stopPropagation()}
      onCancel={(e) => {
        // A file chooser that is closed without a file says so too.
        if (e.target !== e.currentTarget) return;
        e.preventDefault();
        dismiss();
      }}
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
      onPaste={(event) => {
        if (!canUpload || source || !event.clipboardData?.files.length) return;
        event.preventDefault();
        take(event.clipboardData.files);
      }}
    >
      {!inline && <header class="asset-header">
        <h2>{title}</h2>
        {chosen ? <Button disabled={replacing} onClick={dismiss}>{t('media.MediaPicker.done')}</Button>
          : <Close label={t('media.MediaPicker.close_media_library')} disabled={replacing} onClick={dismiss} />}
      </header>}
      {limits && limits.image === 0 && limits.document === 0 && (
        <p class="asset-notice">{t('media.MediaPicker.choose_from_the_library_uploads_are')}</p>
      )}
      {canUpload && !source && (
        <div class="media-upload">
          <input
            ref={file}
            class="sr-only"
            type="file"
            multiple={!pick || !!chosen}
            tabIndex={-1}
            aria-label={t('media.MediaPicker.files_to_upload')}
            accept={accepts(takes)}
            onChange={() => take(file.current?.files)}
          />
          <button type="button" class="file-pick" onClick={() => file.current?.click()}>
            <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 15V4M8 8l4-4 4 4M4 15v5h16v-5" /></svg>
            {pick && !chosen ? t('media.MediaPicker.new_from_this_device', { one }) : FROM_HERE[shown ?? 'any']}
          </button>
          <small>
            {t('media.MediaPicker.drop')}{' '}
            {limits && (takes
              ? t('media.MediaPicker.up_to_each', { limits: sizeOf(limits[takes]) })
              : t('media.MediaPicker.images_up_to_documents_up', { image: sizeOf(limits.image), document: sizeOf(limits.document), video: sizeOf(limits.video) }))}
            {space && <> {t('media.MediaPicker.of_used', { used: sizeOf(space.used), limit: sizeOf(space.limit) })}</>}
          </small>
        </div>
      )}
      <UploadList uploads={uploads} />
      {error && <Problem>{error}</Problem>}
      {notice && <p class="asset-notice" role="status">{notice}</p>}
      {source && (
        <section class="asset-replace" aria-label={t('media.MediaPicker.replace_in_drafts', { one })}>
          <h3>{t('media.MediaPicker.replace_in_drafts_2', { name: source.name })}</h3>
          <p>{replacement ? <>{t('media.MediaPicker.use_in_all_saved_drafts', { strong: <strong>{replacement.name}</strong> })}</>
            : t('media.MediaPicker.choose_another_of_the_in', { several })}</p>
          {replaceError && <Problem>{replaceError}</Problem>}
          <div class="asset-actions">
            <button class="asset-action" type="button" disabled={replacing} onClick={cancelReplacement}>{t('media.MediaPicker.cancel_replacement')}</button>
            {replacement && <button class="asset-action asset-confirm" type="button" disabled={replacing} onClick={() => void applyReplacement()}>
              {replacing ? t('media.MediaPicker.replacing') : t('media.MediaPicker.confirm_replacement')}
            </button>}
          </div>
        </section>
      )}
      <fieldset class="asset-toolbar" disabled={replacing}>
        {!only && !source && (
          <div class="view-toggle" role="group" aria-label={t('media.MediaPicker.kind_of_file')}>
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
          aria-label={t('media.MediaPicker.search', { several })}
          placeholder={t('media.MediaPicker.search', { several })}
          value={query}
          onInput={(e) => changeFilters({ query: e.currentTarget.value })}
        />
        <select
          class="g-select"
          aria-label={shown === 'image' ? t('media.MediaPicker.image_format') : t('media.MediaPicker.file_format')}
          value={type}
          onChange={(e) => changeFilters({ type: e.currentTarget.value })}
        >
          <option value="">{t('media.MediaPicker.all_formats')}</option>
          {formatsOf(shown).map(([mime, label]) => (
            <option key={mime} value={mime}>
              {label}
            </option>
          ))}
        </select>
        {!pick && !source && (
          <button class="asset-action" type="button" aria-pressed={unused} onClick={() => changeFilters({ unused: !unused })}>{t('media.MediaPicker.unused_only')}</button>
        )}
        {(query || type || unused) && (
          <button
            type="button"
            class="asset-clear"
            aria-label={t('media.MediaPicker.clear_filters')}
            onClick={() => {
              searchInput.current?.focus();
              showAll();
            }}
          >
            {t('media.MediaPicker.clear')}
          </button>
        )}
      </fieldset>
      <div class={selected && !source ? 'asset-body has-details' : 'asset-body'}>
        <div>
          <ul class="media-grid" aria-label={t('media.MediaPicker.uploaded', { several })}>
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
                </button>
                {/* Beside the button, whose name is the name of the file. */}
                <small>{factsOf(item)}</small>
              </li>
            ))}
          </ul>
          {loading ? <Skeleton label={t('media.MediaPicker.loading', { several })} /> : (
            !list.length &&
            !listFailed && (
              <p class="asset-empty">
                {source ? t('media.MediaPicker.no_other_found', { several }) : filtered
                  ? t('media.MediaPicker.no_match_these_filters', { several })
                  : canUpload
                    ? t('media.MediaPicker.upload_to', { one, value: shown ? t('media.MediaPicker.see_it_here') : t('media.MediaPicker.start_your_library') })
                    : t('media.MediaPicker.no_in_the_library_yet', { several })}
              </p>
            )
          )}
          {listFailed && (
            <LoadError retry={() => void load(next ?? undefined)}>{t('media.MediaPicker.couldnt_load_the', { several })}</LoadError>
          )}
          {next && !listFailed && (
            <Button class="asset-more" disabled={loading || replacing} onClick={() => void load(next)}>{t('media.MediaPicker.load_more')}</Button>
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
              setNotice(t('media.MediaPicker.saved', { name: item.name }));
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
          <section class="asset-details"><Skeleton label={t('media.MediaPicker.loading_2')} /></section>
        ))}
      </div>
    </Box>
  );
}
