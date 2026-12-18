/** Allow only http(s), same-origin paths, and raster data-image URLs. Rejects javascript:, svg data URLs, and protocol-relative URLs. */
export function safeUrl(value: unknown, img = false): string {
  if (typeof value !== 'string') return '';
  const s = value.trim();
  if (!s || s.length > 2048 || /[\u0000-\u001f\u007f]/.test(s)) return '';
  if (s.startsWith('/') && !s.startsWith('//') && !s.includes('\\')) return s;
  const l = s.toLowerCase();
  if (l.startsWith('https:') || l.startsWith('http:')) {
    try {
      const u = new URL(s);
      if (u.protocol !== 'http:' && u.protocol !== 'https:') return '';
      return s;
    } catch {
      return '';
    }
  }
  if (img && /^data:image\/(?:png|jpe?g|gif|webp);base64,[a-z0-9+/]+=*$/i.test(s)) return s;
  return '';
}
