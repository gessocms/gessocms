/** Inline-link hrefs: https, http, same-origin paths, hash, and mailto only. */
export function safeHref(value: unknown): string {
  if (typeof value !== 'string') return '';
  const s = value.trim();
  if (!s || s.length > 2048 || /[\u0000-\u001f\u007f<>"'\\\s]/.test(s)) return '';
  const l = s.toLowerCase();
  if (l.startsWith('javascript:') || l.startsWith('data:') || l.startsWith('vbscript:')) return '';
  if (l.startsWith('https:') || l.startsWith('http:')) {
    try {
      const u = new URL(s);
      return u.protocol === 'http:' || u.protocol === 'https:' ? s : '';
    } catch {
      return '';
    }
  }
  if (s.startsWith('/') && !s.startsWith('//') && !s.includes('\\')) return s;
  if (s.startsWith('#') && !s.includes('\\')) return s;
  if (l.startsWith('mailto:') && !l.slice(7).includes(':')) return s;
  return '';
}
