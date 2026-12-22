export { safeHref } from './href';
import { safeHref } from './href';

/**
 * Allowlist sanitizer for text edited on the canvas. It keeps the tags publishing keeps
 * (`ALLOWED_TAGS` in gesso-render), so editing imported rich text does not flatten it. Unknown
 * tags are dropped, text is escaped, and `href` is checked with the supplied function.
 */
export function cleanHtml(input: unknown, href: (v: unknown) => string): string {
  const ok = /^(a|b|blockquote|br|code|em|h[2-6]|i|li|ol|p|pre|s|strong|u|ul)$/;
  const drop: Record<string, 1> = { embed: 1, iframe: 1, object: 1, script: 1, style: 1, svg: 1 };
  const esc = (s: string) =>
    s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
  const decode = (s: string) =>
    s.replace(/&(#x?[0-9a-f]+|[a-z]+);/gi, (m, e: string) => {
      const x = e.toLowerCase();
      if (x === 'amp') return '&';
      if (x === 'lt') return '<';
      if (x === 'gt') return '>';
      if (x === 'quot') return '"';
      if (x === 'apos' || x === '#39') return "'";
      if (x === 'nbsp') return '\u00a0';
      if (x[0] === '#') {
        const n = x[1] === 'x' ? parseInt(x.slice(2), 16) : parseInt(x.slice(1), 10);
        if (n === 9 || n === 10 || n === 13 || (n >= 32 && n < 0xd800) || (n > 0xdfff && n <= 0xfffd)) {
          return String.fromCodePoint(n);
        }
      }
      return m;
    });
  if (typeof input !== 'string' || !input) return '';
  const src = input.length > 32768 ? input.slice(0, 32768) : input;
  let out = '';
  const stack: string[] = [];
  let skip = '';
  let i = 0;
  while (i < src.length) {
    const lt = src.indexOf('<', i);
    if (lt < 0) {
      if (!skip) out += esc(decode(src.slice(i)));
      break;
    }
    if (lt > i && !skip) out += esc(decode(src.slice(i, lt)));
    const gt = src.indexOf('>', lt + 1);
    if (gt < 0) {
      if (!skip) out += esc(decode(src.slice(lt)));
      break;
    }
    const raw = src.slice(lt + 1, gt).trim();
    i = gt + 1;
    if (!raw || raw[0] === '!' || raw[0] === '?') continue;
    const closing = raw[0] === '/';
    const spec = (closing ? raw.slice(1) : raw).trim();
    const name = (spec.match(/^[a-z][a-z0-9]*/i)?.[0] ?? '').toLowerCase();
    if (!name) continue;
    if (skip) {
      if (closing && name === skip) skip = '';
      continue;
    }
    if (drop[name]) {
      if (!closing) skip = name;
      continue;
    }
    if (!ok.test(name)) continue;
    if (closing) {
      const idx = stack.lastIndexOf(name);
      if (idx < 0) continue;
      while (stack.length > idx) out += '</' + stack.pop() + '>';
      continue;
    }
    if (name === 'br') {
      out += '<br>';
      continue;
    }
    if (stack.length >= 8) continue;
    if (name === 'a') {
      const m = spec.match(/\bhref\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))/i);
      const h = href(decode(m?.[1] ?? m?.[2] ?? m?.[3] ?? ''));
      out += h ? '<a href="' + esc(h) + '">' : '<a>';
    } else out += '<' + name + '>';
    stack.push(name);
  }
  while (stack.length) out += '</' + stack.pop() + '>';
  return out;
}

export function sanitizeInline(input: unknown): string {
  return cleanHtml(input, safeHref);
}
