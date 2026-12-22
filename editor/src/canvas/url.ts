/**
 * The address a link, button (`img` unset) or image (`img` set) publishes with, or '' when
 * publishing drops it. Same rules as `sanitize_url` in gesso-render.
 * Self-contained: injected into the canvas document via Function.prototype.toString.
 */
export function publishedUrl(value: unknown, img = false): string {
  if (typeof value !== 'string') return '';
  const s = value.trim();
  if (!s || /[\u0000-\u0020\u007f-\u009f<>"'\\]/.test(s)) return '';
  const scheme = /^([a-z+.-]+):/i.exec(s)?.[1].toLowerCase();
  if (!scheme) return /^(\/|\.\/|#|\?)/.test(s) || !s.includes(':') ? s : '';
  if (scheme === 'https' || scheme === 'http') return s;
  if (img) return /^data:image\/(png|jpe?g|gif|webp);base64,[a-z0-9+/]+=*$/i.test(s) ? s : '';
  return scheme === 'mailto' || scheme === 'tel' ? s : '';
}
