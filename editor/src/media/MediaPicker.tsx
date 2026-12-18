import { useEffect, useRef, useState } from 'preact/hooks';
import {
  deleteMedia,
  listMedia,
  MediaInUseError,
  thumbnail,
  toPicked,
  uploadMedia,
  type MediaItem,
  type PickedImage,
} from './api';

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
  const [alt, setAlt] = useState('');
  const [pending, setPending] = useState<MediaItem | null>(null);
  const [warning, setWarning] = useState('');
  const file = useRef<HTMLInputElement>(null);

  const load = (before?: string) =>
    listMedia(before).then(
      (page) => {
        setItems((old) => (before ? [...old, ...page.items] : page.items));
        setNext(page.next);
      },
      (e) => setError(message(e)),
    );
  useEffect(() => void load(), []);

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
      setAlt('');
      if (file.current) file.current.value = '';
    } catch (err) {
      setError(message(err));
    } finally {
      setBusy(false);
    }
  };

  const remove = async (item: MediaItem, force: boolean) => {
    setBusy(true);
    setError('');
    setWarning('');
    try {
      await deleteMedia(item.id, document.cookie, fetch, force);
      setItems((old) => old.filter((x) => x.id !== item.id));
      setPending(null);
    } catch (err) {
      if (err instanceof MediaInUseError && !force) {
        setPending(item);
        setWarning(err.message);
      } else {
        setError(message(err));
        setPending(null);
      }
    } finally {
      setBusy(false);
    }
  };

  return (
    <div class="media-backdrop" onKeyDown={(e) => e.key === 'Escape' && onClose()}>
      <div class="media-picker" role="dialog" aria-modal="true" aria-label="Media library">
        <header>
          <h2>Media</h2>
          <button type="button" class="icon-btn" aria-label="Close media library" onClick={onClose}>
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
        {warning && (
          <p role="alert" class="load-error">
            {warning}{' '}
            {pending && (
              <button type="button" class="content-link" disabled={busy} onClick={() => void remove(pending, true)}>
                Delete anyway
              </button>
            )}
          </p>
        )}
        <ul class="media-grid" aria-label="Uploaded images">
          {items.map((item) => (
            <li key={item.id}>
              <button type="button" title={item.name} onClick={() => onPick?.(toPicked(item))}>
                <img src={thumbnail(item)} alt={item.alt || item.name} loading="lazy" width={120} height={120} />
                <span>{item.name}</span>
              </button>
              <button
                type="button"
                class="content-link"
                aria-label={`Delete ${item.name}`}
                disabled={busy}
                onClick={() => void remove(item, false)}
              >
                Delete
              </button>
            </li>
          ))}
        </ul>
        {items.length === 0 && !error && <p class="load-error">No images yet.</p>}
        {next && (
          <button type="button" onClick={() => void load(next)}>
            Load more
          </button>
        )}
      </div>
    </div>
  );
}
