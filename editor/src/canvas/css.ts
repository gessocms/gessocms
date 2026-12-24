import type { StyleKey } from '../state/types';

/** Same keys as `Key` and `styles.json` in gesso-core, so a stored page always opens. Self-contained: injected into the canvas iframe via Function.prototype.toString. */
export function cssOk(k: unknown, v: unknown): v is string {
  return (
    typeof k === 'string' &&
    typeof v === 'string' &&
    v.trim().length > 0 &&
    v.length < 257 &&
    /^((tablet|mobile):)?((hover|focus):(?=(background|border)-color$|box-shadow$|color$|opacity$|text-decoration$))?(align-(items|self)|aspect-ratio|background(-(color|image|position|repeat|size))?|border(-(top|right|bottom|left|width|style|color|radius))?|bottom|box-shadow|color|cursor|display|filter|flex(-(basis|direction|grow|shrink|wrap))?|font-(family|size|style|weight)|(row-|column-)?gap|grid-(column|row|template-(columns|rows))|(min-|max-)?(width|height)|justify-content|left|letter-spacing|line-height|(padding|margin)(-(top|right|bottom|left))?|object-(fit|position)|opacity|order|overflow(-(wrap|x|y))?|position|right|text-(align|decoration|overflow|transform)|top|transform|transition|visibility|white-space|word-break|z-index)$/.test(
      k,
    ) &&
    !/[\\\x00-\x1f\x7f@<>{};]|\/\*/.test(v) &&
    /^[a-zA-Z0-9#.,%+\-*/()!\s'"_]+$/.test(v) &&
    [...v.matchAll(/([a-z0-9_-]*)\(/gi)].every((m) =>
      /^(calc|clamp|hsla?|rgba?|var|min|max|minmax|repeat|(linear|radial)-gradient)$/i.test(m[1] ?? ''),
    )
  );
}

export function isStyleName(k: string): k is StyleKey {
  return cssOk(k, '0');
}
