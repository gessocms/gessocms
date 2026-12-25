/** The file of the library that an address shows, if it is a picture from there. */
export function mediaId(src: unknown): string | null {
  if (typeof src !== 'string') return null;
  return /^\/media\/([0-9a-f]{64})(-\d{1,5})?\.(jpg|png|webp|gif|svg)$/.exec(src)?.[1] ?? null;
}
