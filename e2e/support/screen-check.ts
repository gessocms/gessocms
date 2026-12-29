/** One thing wrong with a screen, in words that help to find it. */
export type Problem = string;

/**
 * Checks what is on screen now. Runs inside the page (`page.evaluate`), so it
 * can use nothing from this module. With a dialog open only the dialog counts:
 * the page behind it cannot be used.
 */
export function checkScreen(options: { headings: boolean }): Problem[] {
  // As it is once it stands still: text that fades in is pale for a moment. What goes round for ever is left alone.
  for (const one of document.getAnimations()) if (one.effect?.getComputedTiming().endTime !== Infinity) one.finish();
  const problems: Problem[] = [];
  const dialogs = [...document.querySelectorAll<HTMLElement>('dialog[open]')].filter((d) => d.matches(':modal'));
  const root: HTMLElement = dialogs.at(-1) ?? document.body;

  type Rgba = [number, number, number, number];
  const canvas = document.createElement('canvas').getContext('2d', { willReadFrequently: true })!;
  canvas.canvas.width = canvas.canvas.height = 1;
  const parsed = new Map<string, Rgba>();
  /** Any CSS color, also `color-mix()` and `oklch()`, as sRGB. */
  const rgba = (css: string): Rgba => {
    const known = parsed.get(css);
    if (known) return known;
    canvas.clearRect(0, 0, 1, 1);
    canvas.fillStyle = '#000';
    canvas.fillStyle = css;
    canvas.fillRect(0, 0, 1, 1);
    const [r, g, b, a] = canvas.getImageData(0, 0, 1, 1).data;
    const color: Rgba = [r, g, b, a / 255];
    parsed.set(css, color);
    return color;
  };
  const over = (top: Rgba, under: Rgba): Rgba => {
    const mix = (i: 0 | 1 | 2) => top[i] * top[3] + under[i] * (1 - top[3]);
    return [mix(0), mix(1), mix(2), 1];
  };
  const luminance = (color: Rgba) => {
    const [r, g, b] = color.slice(0, 3).map((v) => {
      const s = v / 255;
      return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
    });
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
  };
  const ratio = (a: Rgba, b: Rgba) => {
    const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
    return (hi + 0.05) / (lo + 0.05);
  };
  const colorsIn = (image: string) =>
    image.includes('gradient') ? (image.match(/(?:rgba?|color|oklch|oklab|hsla?)\([^()]*\)/g) ?? []) : [];
  /** Colors that can be behind an element: one, or each stop of a gradient. */
  const behind = (el: Element): Rgba[] => {
    const layers: Rgba[][] = [];
    for (let at: Element | null = el; at; at = at.parentElement) {
      const style = getComputedStyle(at);
      // The arrow of a select is drawn beside the text, never behind it.
      const drawn = style.backgroundRepeat.includes('no-repeat') && /^\d+px \d+px$/.test(style.backgroundSize) && parseFloat(style.backgroundSize) < 16;
      const stops = drawn ? [] : colorsIn(style.backgroundImage).map(rgba);
      if (stops.length) layers.push(stops);
      const color = rgba(style.backgroundColor);
      if (color[3] > 0) layers.push([color]);
      if (color[3] === 1 || (stops.length && stops.every((s) => s[3] === 1))) break;
      if (at.matches(':modal')) break;
    }
    let under: Rgba[] = [[255, 255, 255, 1]];
    for (const layer of layers.reverse()) {
      under = layer.flatMap((top) => under.map((color) => over(top, color))).slice(0, 16);
    }
    return under;
  };

  const shown = (el: Element) =>
    el.checkVisibility({ opacityProperty: true, visibilityProperty: true, contentVisibilityAuto: true }) &&
    el.getClientRects().length > 0;
  /** Hidden from sight on purpose, for screen readers only. */
  const clipped = (el: Element) => {
    for (let at: Element | null = el; at && at !== root; at = at.parentElement) {
      const box = at.getBoundingClientRect();
      const style = getComputedStyle(at);
      if ((box.width <= 1 || box.height <= 1) && style.overflow !== 'visible') return true;
      if (style.clipPath === 'inset(50%)') return true;
    }
    return false;
  };
  const disabled = (el: Element) => !!el.closest(':disabled, [aria-disabled="true"]') || !!el.closest('label')?.querySelector(':disabled');
  const tell = (el: Element) => {
    const id = el.id ? `#${el.id}` : '';
    const names = typeof el.className === 'string' && el.className ? `.${el.className.trim().split(/\s+/).join('.')}` : '';
    const text = (el.getAttribute('aria-label') || el.textContent || '').trim().replace(/\s+/g, ' ').slice(0, 40);
    const parent = el.parentElement;
    const up = parent && parent !== document.body ? `${parent.tagName.toLowerCase()}${typeof parent.className === 'string' && parent.className ? `.${parent.className.trim().split(/\s+/)[0]}` : ''} > ` : '';
    return `${up}${el.tagName.toLowerCase()}${id}${names} "${text}"`;
  };

  // Contrast of text, as WCAG AA asks for it. Disabled controls are exempt there.
  const contrast = (el: Element, color: string, what: string) => {
    const style = getComputedStyle(el);
    const size = parseFloat(style.fontSize);
    const need = size >= 24 || (size >= 18.66 && Number(style.fontWeight) >= 700) ? 3 : 4.5;
    let opacity = 1;
    for (let at: Element | null = el; at; at = at.parentElement) opacity *= Number(getComputedStyle(at).opacity);
    const text = rgba(color);
    const worst = Math.min(
      ...behind(el).map((under) => ratio(over([text[0], text[1], text[2], text[3] * opacity], under), under)),
    );
    if (worst < need) problems.push(`contrast ${worst.toFixed(2)} below ${need}: ${what} ${tell(el)}`);
  };
  const texts = new Set<Element>();
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  while (walker.nextNode()) {
    const el = walker.currentNode.parentElement;
    if (el && walker.currentNode.textContent?.trim() && !el.closest('script, style, noscript, option, svg')) texts.add(el);
  }
  for (const el of texts) {
    if (!shown(el) || disabled(el) || clipped(el) || el.closest('[aria-hidden="true"]')) continue;
    contrast(el, getComputedStyle(el).color, 'text');
  }
  for (const el of root.querySelectorAll<HTMLInputElement>('input, textarea, select')) {
    if (!shown(el) || disabled(el) || clipped(el) || ['checkbox', 'radio', 'range', 'color', 'file', 'hidden'].includes(el.type)) continue;
    contrast(el, getComputedStyle(el).color, 'value of');
    if (el.placeholder && !el.value) contrast(el, getComputedStyle(el, '::placeholder').color, 'placeholder of');
  }

  // A name for every control. A placeholder is not one: it goes away.
  const textOf = (el: Element | null): string => {
    if (!el) return '';
    if (el.getAttribute('aria-label')?.trim()) return el.getAttribute('aria-label')!;
    let out = '';
    for (const child of el.childNodes) {
      if (child.nodeType === Node.TEXT_NODE) out += child.textContent;
      else if (child instanceof HTMLImageElement) out += child.alt;
      else if (child instanceof Element && child.getAttribute('aria-hidden') !== 'true') {
        out += child instanceof SVGElement ? (child.querySelector('title')?.textContent ?? '') : textOf(child);
      }
    }
    return out;
  };
  const nameOf = (el: Element) => {
    const by = el.getAttribute('aria-labelledby');
    if (by) return by.split(/\s+/).map((id) => textOf(document.getElementById(id))).join(' ');
    if (el.getAttribute('aria-label')?.trim()) return el.getAttribute('aria-label')!;
    if (el instanceof HTMLInputElement || el instanceof HTMLSelectElement || el instanceof HTMLTextAreaElement) {
      const labels = [...(el.labels ?? [])].map((label) => {
        const copy = label.cloneNode(true) as Element;
        copy.querySelectorAll('input, select, textarea').forEach((inner) => inner.remove());
        return textOf(copy);
      });
      if (labels.join('').trim()) return labels.join(' ');
      if (el instanceof HTMLInputElement && ['submit', 'button', 'reset'].includes(el.type)) return el.value;
      return el.title;
    }
    return textOf(el) || el.getAttribute('title') || '';
  };
  const controls =
    'button, a[href], input:not([type="hidden"]), select, textarea, summary, iframe, [role="button"], [role="tab"], [role="switch"], [role="checkbox"], [role="slider"], [role="combobox"], [role="menuitem"], [contenteditable="true"]';
  for (const el of root.querySelectorAll(controls)) {
    if (!shown(el) || el.closest('[aria-hidden="true"], [inert]')) continue;
    if (!nameOf(el).trim()) problems.push(`no name: ${tell(el)}`);
  }

  // One heading that says which screen this is.
  if (options.headings) {
    const titles = [...document.querySelectorAll('h1')].filter((h) => shown(h));
    if (titles.length !== 1) problems.push(`${titles.length} h1 headings: ${titles.map((h) => h.textContent?.trim()).join(' | ')}`);
    else if (!titles[0].textContent?.trim()) problems.push('the h1 is empty');
  } else if (root !== document.body && !nameOf(root).trim()) {
    problems.push(`no name: ${tell(root)}`);
  }

  // Nothing sticks out sideways, of the page or of the dialog.
  const page = document.documentElement;
  if (page.scrollWidth > page.clientWidth) problems.push(`the page is ${page.scrollWidth - page.clientWidth}px too wide: ${widest(document.body, page.clientWidth)}`);
  if (root !== document.body && root.scrollWidth > root.clientWidth + 1) {
    problems.push(`the dialog is ${root.scrollWidth - root.clientWidth}px too wide: ${widest(root, root.getBoundingClientRect().right)}`);
  }
  function widest(within: Element, edge: number) {
    const out = [...within.querySelectorAll('*')].filter((el) => shown(el) && el.getBoundingClientRect().right > edge + 1);
    return out.slice(-3).map(tell).join(', ');
  }
  return [...new Set(problems)];
}
