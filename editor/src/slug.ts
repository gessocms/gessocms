const MAX_SLUG_LEN = 64;

/**
 * The slug that the server would make of a title. Empty when only the server
 * can spell it, as with `Größe` or `Команда`: leave the slug out then.
 */
export function slugify(title: string): string {
  const plain = title.normalize('NFKD').replace(/[\p{M}'’]/gu, '').toLowerCase();
  if (/(?![a-z0-9])[\p{L}\p{N}]/u.test(plain)) return '';
  return plain
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-/, '')
    .slice(0, MAX_SLUG_LEN)
    .replace(/-$/, '');
}
