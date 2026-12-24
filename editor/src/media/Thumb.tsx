import { thumbnail, type MediaItem } from './api';
import { extensionOf } from './formats';

/** A file in a list: the picture itself, the first frame of a video, or a sheet with its extension. */
export function Thumb({ item }: { item: MediaItem }) {
  if (item.kind === 'image') {
    return <img src={thumbnail(item)} alt={item.alt ?? ''} loading="lazy" width={item.width} height={item.height} />;
  }
  // The time in the address makes phones show a frame instead of nothing.
  if (item.kind === 'video') return <video src={`${item.src}#t=0.1`} preload="metadata" muted playsInline tabIndex={-1} aria-hidden="true" />;
  // Drawn as an ornament: the name beside it says what the file is.
  return (
    <span class="file-icon" aria-hidden="true" data-type={extensionOf(item.src).toUpperCase()}>
      <svg viewBox="0 0 24 24" width="36" height="36" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linejoin="round">
        {item.kind === 'audio'
          ? <path d="M9 17V6l10-2v11M9 17a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0Zm10-2a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0Z" />
          : <path d="M6 3h8l4 4v14H6zM14 3v4h4M9 12h6M9 15h6M9 18h4" />}
      </svg>
    </span>
  );
}
