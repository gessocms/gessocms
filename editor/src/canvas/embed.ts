import { t } from '../words';

/**
 * Provider of an embed address, or null when publishing leaves the embed out. Same rules as
 * `parse_embed` in gesso-render. The canvas shows a card and never contacts the provider.
 * Self-contained: injected into the canvas document via Function.prototype.toString.
 */
export function embedOf(value: unknown): { provider: string; title: string } | null {
  if (typeof value !== 'string' || value.split(/[?#]/)[0].includes('..')) return null;
  let u: URL;
  try {
    u = new URL(value.trim());
  } catch {
    return null;
  }
  if (u.protocol !== 'https:') return null;
  const host = u.hostname.replace(/^(www\.)+/, '');
  const path = u.pathname.split('/').slice(1);
  const parts = path.filter(Boolean);
  const q = (k: string) => u.searchParams.get(k) ?? '';
  const yt = (id = '') => /^[\w-]{8,16}$/.test(id.trim());
  if (host === 'youtu.be' ? yt(path[0]) : /^((m\.)?youtube|youtube-nocookie)\.com$/.test(host) &&
    (path[0] === 'watch' ? yt(q('v')) : /^(embed|shorts|live|v)$/.test(path[0]) && yt(path[1]))) {
    return { provider: 'youtube', title: t('canvas.embed.youtube_video') };
  }
  if ((host === 'vimeo.com' && /^\d{1,12}$/.test(parts[0] ?? '')) ||
    (host === 'player.vimeo.com' && parts[0] === 'video' && /^\d{1,12}$/.test(parts[1] ?? ''))) {
    return { provider: 'vimeo', title: t('canvas.embed.vimeo_video') };
  }
  if ((host === 'maps.google.com' && q('output') === 'embed' && /^[\p{L}\p{M}\p{N} ,.\-_+'’&\/#()]{1,200}$/u.test(q('q'))) ||
    (/^google\.(com|co\.uk|de)$/.test(host) && /^\/maps\/embed(\/|$)/.test(u.pathname) && /^[\w!.*()~-]{1,2048}$/.test(q('pb')))) {
    return { provider: 'maps', title: t('canvas.embed.google_map') };
  }
  if (host === 'calendly.com' && parts.length > 0 && parts.length < 3 && parts.every((s) => /^[\w-]{1,64}$/.test(s))) {
    return { provider: 'calendly', title: t('canvas.embed.calendly_scheduler') };
  }
  return null;
}
