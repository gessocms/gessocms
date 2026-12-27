import { t } from '../words';
import { alsoAccepts, photoFormat } from './photo';

// The files the library takes. The server decides by what is in a file; this
// list only helps to choose one and to say what it is.

export type MediaKind = 'image' | 'video' | 'audio' | 'document';

/** [name, extension, kind] by type. */
const FORMATS: Record<string, [string, string, MediaKind]> = {
  'image/jpeg': ['JPEG', 'jpg', 'image'],
  'image/png': ['PNG', 'png', 'image'],
  'image/webp': ['WebP', 'webp', 'image'],
  'image/gif': ['GIF', 'gif', 'image'],
  'image/svg+xml': ['SVG', 'svg', 'image'],
  'video/mp4': ['MP4', 'mp4', 'video'],
  'video/webm': ['WebM', 'webm', 'video'],
  'audio/mpeg': ['MP3', 'mp3', 'audio'],
  'audio/mp4': ['M4A', 'm4a', 'audio'],
  'audio/ogg': [t('media.formats.ogg'), 'ogg', 'audio'],
  'audio/wav': ['WAV', 'wav', 'audio'],
  'application/pdf': ['PDF', 'pdf', 'document'],
  'application/vnd.openxmlformats-officedocument.wordprocessingml.document': [t('media.formats.word'), 'docx', 'document'],
  'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet': [t('media.formats.excel'), 'xlsx', 'document'],
  'application/vnd.openxmlformats-officedocument.presentationml.presentation': ['PowerPoint', 'pptx', 'document'],
  'application/vnd.oasis.opendocument.text': [t('media.formats.opendocument_text'), 'odt', 'document'],
  'application/vnd.oasis.opendocument.spreadsheet': [t('media.formats.opendocument_sheet'), 'ods', 'document'],
  'text/plain': [t('media.formats.text'), 'txt', 'document'],
  'text/csv': ['CSV', 'csv', 'document'],
  'text/vtt': [t('media.formats.captions_webvtt'), 'vtt', 'document'],
};

export const KINDS: MediaKind[] = ['image', 'video', 'audio', 'document'];
export const isMediaKind = (v: unknown): v is MediaKind => KINDS.some((kind) => kind === v);

export const formatName = (mime: string) => FORMATS[mime]?.[0] ?? mime;
export const extensionOf = (src: string) => /\.(\w+)$/.exec(src)?.[1] ?? '';

/** The formats of one kind, or all of them, as [type, name]. */
export const formatsOf = (kind?: MediaKind): [string, string][] =>
  Object.entries(FORMATS)
    .filter(([, format]) => !kind || format[2] === kind)
    .map(([mime, [name]]) => [mime, name]);

/** For the `accept` of a file input. Extensions too, as few systems know every type. */
export const accepts = (kind?: MediaKind) =>
  Object.entries(FORMATS)
    .filter(([, format]) => !kind || format[2] === kind)
    .map(([mime, [, ext]]) => `${mime},.${ext === 'jpg' ? 'jpg,.jpeg' : ext}`)
    .join() + (!kind || kind === 'image' ? alsoAccepts() : '');

/** What a file of the visitor's computer seems to be, or null when the library does not take it. A photo that
 *  can be made into a JPEG is an image. */
export function kindOfFile(file: { name: string; type: string }): MediaKind | null {
  const ext = extensionOf(file.name.toLowerCase()).replace(/^jpe$|^jpeg$/, 'jpg').replace(/^og[ab]$|^opus$/, 'ogg').replace(/^m4v$/, 'mp4');
  if (photoFormat(file)) return 'image';
  const found = FORMATS[file.type] ?? Object.values(FORMATS).find((format) => format[1] === ext);
  return found?.[2] ?? null;
}

/** With a space that does not break the line. */
export function sizeOf(bytes: number): string {
  if (bytes < 1024) return `${bytes}\u00a0B`;
  const kb = bytes / 1024;
  if (kb < 1000) return `${Math.round(kb)}\u00a0KB`;
  const mb = kb / 1024;
  return `${mb < 10 ? Math.round(mb * 10) / 10 : Math.round(mb)}\u00a0MB`;
}

export function lengthOf(ms: number): string {
  const s = Math.max(1, Math.round(ms / 1000));
  const two = (n: number) => String(n).padStart(2, '0');
  const h = Math.floor(s / 3600);
  return (h ? `${h}:${two(Math.floor((s % 3600) / 60))}` : `${Math.floor(s / 60)}`) + `:${two(s % 60)}`;
}
