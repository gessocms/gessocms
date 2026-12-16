import { useEffect, useRef, useState } from 'preact/hooks';
import { listMedia, thumbnail, toPicked, uploadMedia, type MediaItem, type PickedImage } from './api';

const message = (e: unknown) => (e instanceof Error ? e.message : 'Something went wrong.');

/**
 * Modal media library: a grid of thumbnails (the 480px variant), an upload
 * button with optional alt text, and an error line. Loaded on demand as
 * `assets/media.js`; nothing here ships in the initial bundle.
 */
export function MediaPicker({ onPick, onClose }: { onPick?: (image: PickedImage) => void; onClose: () => void }) {
  const [items, setItems] = useState<MediaItem[]>([]);
  const [next, setNext] = useState<string | null>(null);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const dialog = useRef<HTMLDialogElement>(null);
  const [selected, select] = useState<MediaItem>();
  const [query, search] = useState('');
  const [loading, setLoading] = useState(true);
  const matches = items.filter(item => (item.name + ' ' + item.alt).toLowerCase().includes(query.trim().toLowerCase()));
  const [alt, setAlt] = useState('');
  const file = useRef<HTMLInputElement>(null);

  const load = (before?: string) =>
    listMedia(before).then(
      (page) => {
        setItems((old) => (before ? [...old, ...page.items] : page.items));
        setNext(page.next);
      },
      (e) => setError(message(e)),
    );
  useEffect(() => {
    dialog.current?.showModal();
    void load().finally(() => setLoading(false));
  }, []);

  const upload = async (e: Event) => {
    e.preventDefault();
    const f = file.current?.files?.[0];
    if (!f) return setError('Choose an image first.');
    setBusy(true);
    setError('');
    try {
      const item = await uploadMedia(f, alt.trim());
      // A repeated upload returns the existing item: show it once, first.
      setItems((old) => [item, ...old.filter((x) => x.id !== item.id)]);
      search('');
      select(undefined);
      setAlt('');
      if (file.current) file.current.value = '';
    } catch (err) {
      setError(message(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <dialog class="media-picker asset-library" aria-label="Media library" ref={dialog} onClose={onClose}>
        <header>
          <h2>{onPick ? 'Choose an image' : 'Media library'}</h2>
          <button type="button" class="icon-btn" aria-label="Close media library" onClick={() => dialog.current?.close()}>
            ×
          </button>
        </header>
        <form class="media-upload" onSubmit={upload}>
          <input ref={file} type="file" aria-label="Image file" accept="image/jpeg,image/png,image/webp,image/gif,image/svg+xml" />
          <input
            type="text"
            aria-label="Alt text"
            placeholder="Alt text (optional)"
            maxLength={300}
            value={alt}
            onInput={(e) => setAlt(e.currentTarget.value)}
          />
          <button type="submit" disabled={busy}>
            {busy ? 'Uploading…' : 'Upload'}
          </button>
        </form>
        {error && (
          <p role="alert" class="load-error">
            {error}
          </p>
        )}
        {selected && <section class="asset-details">
          <img src={selected.src} alt={selected.alt} />
          <div><strong>{selected.name}</strong>
            <p>{selected.width} × {selected.height} · {Math.ceil(selected.bytes / 1024)} KB</p>
            <p>{selected.alt || 'No alternative text'}</p>
            <a href={selected.src} download={selected.name}>Download original</a>
          </div>
          <button class="icon-btn" aria-label="Close details" onClick={() => select(undefined)}>×</button>
        </section>}
        {!!items.length && <input type="search" aria-label="Filter loaded images" placeholder="Filter loaded images by name or description"
          value={query} onInput={e => search(e.currentTarget.value)} />}
        <ul class="media-grid" aria-label="Uploaded images">
          {matches.map((item) => (
            <li key={item.id}>
              <button type="button" title={item.name} onClick={() => onPick ? onPick(toPicked(item)) : select(item)}>
                <img src={thumbnail(item)} alt={item.alt || item.name} loading="lazy" width={120} height={120} />
                <span>{item.name}</span>
                <small>{item.width} × {item.height}</small>
              </button>
            </li>
          ))}
        </ul>
        {loading ? <p role="status">Loading images…</p> : !matches.length && !error &&
          <p class="asset-empty">{items.length ? 'No matching images in this group.' : 'Upload a photo or illustration to start your library.'}</p>}
        {next && (
          <button type="button" onClick={() => void load(next)}>
            Load more
          </button>
        )}
    </dialog>
  );
}
