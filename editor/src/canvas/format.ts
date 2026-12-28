/**
 * Bold, italic and a link for words that are selected in a heading or a plain text of the page. Longer
 * texts have the writing editor. A part of `assets/hands.js`, in the sandbox of the canvas.
 */
import { t } from '../words';
import type { Stage } from './stage';

/** The text that is written, when it may hold formatted words. The label of a button may not. */
const textOf = (stage: Stage): HTMLElement | null => {
  const { id, writing } = stage.now();
  const el = writing === 'line' && id ? stage.find(id) : null;
  return el instanceof HTMLElement && el.contentEditable === 'true' ? el : null;
};

/** The link that the selection begins in. */
function linkAt(el: HTMLElement): HTMLAnchorElement | null {
  const node = getSelection()?.anchorNode;
  const link = (node instanceof Element ? node : node?.parentElement)?.closest('a');
  return link && el.contains(link) ? link : null;
}

/** A heading is bold already, so there is nothing to choose. */
const isBold = (el: HTMLElement) => Number(getComputedStyle(el).fontWeight) >= 600;

/** Ask for an address and put it on the selected words, on the link the cursor is in, or on the word at the cursor. */
export async function link(stage: Stage): Promise<void> {
  const el = textOf(stage);
  const s = getSelection();
  if (!el || !s?.rangeCount) return;
  const now = linkAt(el);
  if (s.isCollapsed) {
    if (now) s.selectAllChildren(now);
    else s.modify('move', 'backward', 'word'), s.modify('extend', 'forward', 'word');
  }
  if (s.isCollapsed) return;
  const range = s.getRangeAt(0).cloneRange();
  const { value } = await stage.ask('link', { href: now?.getAttribute('href') ?? '' });
  if (textOf(stage) !== el) return;
  el.focus();
  s.removeAllRanges();
  s.addRange(range);
  const href = (value as { href?: unknown } | undefined)?.href;
  if (typeof href === 'string') document.execCommand(href ? 'createLink' : 'unlink', false, href);
}

type Name = 'bold' | 'italic' | 'link';

export function format(stage: Stage, make: (name: Name, label: string, act: () => void) => HTMLButtonElement, zoom: () => number) {
  const bar = document.createElement('div');
  bar.className = 'bar words';
  bar.hidden = true;
  bar.setAttribute('role', 'toolbar');
  bar.setAttribute('aria-label', t('canvas.format.selected_words'));
  const act = (name: 'bold' | 'italic') => () => (document.execCommand(name), paint());
  const [bold, italic, to] = [
    make('bold', t('richtext.Toolbar.bold'), act('bold')),
    make('italic', t('richtext.Toolbar.italic'), act('italic')),
    make('link', t('richtext.Panels.link'), () => void link(stage).then(() => paint())),
  ];
  bar.append(bold, italic, to);
  const touch = matchMedia('(pointer: coarse)');

  function paint(busy = false): void {
    const el = textOf(stage);
    const s = getSelection();
    const range = el && s?.rangeCount && el.contains(s.anchorNode) && el.contains(s.focusNode) ? s.getRangeAt(0) : null;
    const now = el && range && linkAt(el);
    bar.hidden = busy || !range || !(now || String(s).trim());
    if (bar.hidden) return;
    bold.hidden = isBold(el!) && !el!.querySelector('b,strong');
    bold.setAttribute('aria-pressed', String(document.queryCommandState('bold')));
    italic.setAttribute('aria-pressed', String(document.queryCommandState('italic')));
    to.setAttribute('aria-pressed', String(!!now));
    const z = zoom();
    const r = (now && s!.isCollapsed ? now : range!).getBoundingClientRect();
    const [width, height] = [bar.offsetWidth * z, bar.offsetHeight * z];
    const [above, below] = [r.top - height - 8 * z, r.bottom + 8 * z];
    // A phone has tools of its own above the words.
    const y = touch.matches ? (below + height > innerHeight ? above : below) : above < 4 * z ? below : above;
    const x = Math.max(4 * z, Math.min(r.left + (r.width - width) / 2, document.documentElement.clientWidth - width - 4 * z));
    bar.style.transform = `translate(${x}px,${y}px) scale(${z})`;
    bar.style.visibility = r.bottom < 0 || r.top > innerHeight ? 'hidden' : '';
  }
  return { bar, paint };
}
