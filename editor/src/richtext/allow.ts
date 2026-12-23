import list from '../../../crates/gesso-render/src/richtext.json';
import { embedOf } from '../canvas/embed';
import { publishedUrl } from '../canvas/url';

/** What rich text may hold. The server cleans saved text with the same file. */
export const SIZES: readonly string[] = list.sizes;
export const REL: readonly string[] = list.rel;
export const elements = list.elements as Record<string, string[][]>;
export const renamed = list.rename as Record<string, string>;
export const dropped = new Set(list.drop);

/** The address when a link may hold it, else null. */
export function linkOf(value: unknown): string | null {
  return publishedUrl(value) || null;
}

/** Id of a media library file, or null for an address that is not one. */
export function mediaId(src: unknown): string | null {
  if (typeof src !== 'string') return null;
  return /^\/media\/([0-9a-f]{64})(-\d{1,5})?\.(jpg|png|webp|gif|svg)$/.exec(src)?.[1] ?? null;
}

/** What a file is in a text: something that plays, or something to open. */
export type FileKind = 'video' | 'audio' | 'file';

/** The kind of a library file that is not a picture, or null for any other address. */
export function fileKind(src: unknown): FileKind | null {
  const ext = typeof src === 'string' ? /^\/media\/[0-9a-f]{64}\.([a-z0-9]{1,4})$/.exec(src)?.[1] : undefined;
  if (!ext || mediaId(src)) return null;
  return list.video.includes(ext) ? 'video' : list.audio.includes(ext) ? 'audio' : 'file';
}

export function embedUrl(value: unknown): string | null {
  return typeof value === 'string' && embedOf(value) ? value.trim() : null;
}

export function languageOf(className: string | null | undefined): string {
  return /(?:^|\s)language-([a-z0-9+#._-]{1,32})(?=\s|$)/.exec(className ?? '')?.[1] ?? '';
}

export function relOf(value: unknown): string | null {
  if (typeof value !== 'string') return null;
  const words = value.toLowerCase().split(/\s+/);
  return REL.filter((r) => words.includes(r)).join(' ') || null;
}

/** A whole number from 1 to `max`, else null. */
export function count(value: unknown, max: number): number | null {
  const n = typeof value === 'number' ? value : typeof value === 'string' && /^\+?\d+$/.test(value.trim()) ? Number(value) : 0;
  return Number.isInteger(n) && n >= 1 && n <= max ? n : null;
}
