import type { StyleName } from '../state/types';

/** Self-contained: injected into the canvas iframe via Function.prototype.toString. */
export function cssOk(k: unknown, v: unknown): v is string {
  return (
    typeof k === 'string' &&
    typeof v === 'string' &&
    v.trim().length > 0 &&
    v.length < 257 &&
    /^(display|flex|flex-direction|flex-wrap|align-items|justify-content|(row-|column-)?gap|(padding|margin)(-(top|right|bottom|left))?|(min-|max-)?(width|height)|font-(family|size|weight)|line-height|letter-spacing|text-align|color|background-color|border(-(top|right|bottom|left|width|style|color|radius))?|box-shadow|opacity)$/.test(
      k,
    ) &&
    !/[\\\x00-\x1f\x7f@<>{};]|\/\*/.test(v) &&
    /^[a-zA-Z0-9#.,%+\-*/()!\s'"_]+$/.test(v) &&
    [...v.matchAll(/([a-z0-9_-]*)\(/gi)].every((m) =>
      /^(calc|clamp|hsla?|rgba?|var|min|max|(linear|radial)-gradient)$/i.test(m[1] ?? ''),
    )
  );
}

export function isStyleName(k: string): k is StyleName {
  return cssOk(k, '0');
}
