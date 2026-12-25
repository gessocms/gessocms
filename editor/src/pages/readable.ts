import type { LookStyle, Named } from '../look/names';
import type { Node } from '../state/types';
import { contrast, palette, READABLE } from './themeColors';
import { t } from '../words';

/** Lowest contrast for large text in WCAG 2.2 AA. */
const LARGE = 3;
const PLAIN = { ink: '#18181b', paper: '#ffffff' };

/** `#rrggbb`, or null for what cannot be told without drawing the page. */
type Color = string | null;
type Around = { color: Color; back: Color };

type Look = Pick<LookStyle, 'id' | 'style'>;
/** What is needed of the names and styles of a site. */
export type SiteDesign = { colors: Omit<Named, 'name'>[]; type: Omit<Named, 'name'>[]; text: Look[]; buttons: Look[] };
/** A block whose words are hard to tell from what is behind them. */
export interface Hard {
  id: string;
  words: string;
  ratio: number;
  needed: number;
}

/** The value behind a name, or the text as it is. */
const meant = (value: string, names: Record<string, string>) => names[value.trim()] ?? value;

function read(value: string, colors: Record<string, string>, names: Record<string, string>): Color {
  const v = meant(value, names).trim().toLowerCase();
  if (v === 'white') return '#ffffff';
  if (v === 'black') return '#000000';
  if (/^#[\da-f]{6}$/.test(v)) return v;
  if (/^#[\da-f]{3}$/.test(v)) return '#' + [...v.slice(1)].map((c) => c + c).join('');
  return colors[/^var\(--site-([\w-]+)\)$/.exec(v)?.[1] ?? ''] ?? null;
}

function isLarge(node: Node, size: string): boolean {
  const [, count, unit] = /^([\d.]+)(px|rem|em)$/.exec(size) ?? [];
  if (count) return Number(count) * (unit === 'px' ? 1 : 16) >= 24;
  return node.kind === 'heading' && (node.props.level ?? 1) <= 3;
}

/** Blocks whose color is too close to the color behind them, from top to bottom. */
export function hardParts(root: Node, theme?: { ink: string; paper: string; accent?: string } | null, design?: SiteDesign | null): Hard[] {
  const colors: Record<string, string> = palette(theme ?? PLAIN);
  // The others follow from the theme, which may be one that is not saved yet.
  const own = design?.colors.filter((name) => name.changed || !name.builtIn) ?? [];
  const names = Object.fromEntries([...own, ...(design?.type ?? [])].map(({ css, value }) => [css, value]));
  const found: Hard[] = [];
  const visit = (node: Node, around: Around) => {
    // What the block says itself wins over the style it wears.
    const worn = 'look' in node.props && node.props.look;
    const looks = node.kind === 'button' ? design?.buttons : design?.text;
    const style: Partial<Record<string, string>> = { ...(worn && looks?.find(({ id }) => id === worn)?.style), ...node.style };
    if (style.display === 'none') return;
    let { color, back } = around;
    // It may lie on top of anything.
    if (/^(absolute|fixed)$/.test(style.position ?? '')) back = null;
    const paint = style['background-color'] ?? style.background;
    if (paint && !/^(none|transparent|inherit)$/.test(paint)) back = read(paint, colors, names);
    if (style['background-image'] && style['background-image'] !== 'none') back = null;
    if (style.color && style.color !== 'inherit') color = read(style.color, colors, names);
    // Links have the color of the theme, whatever is around them.
    else if (node.kind === 'link' || node.kind === 'button') color = style.color ? color : read('var(--site-link)', colors, names);
    const text = 'text' in node.props ? node.props.text : 'label' in node.props ? node.props.label : '';
    const words = typeof text === 'string' ? text.replace(/<[^>]+>/g, ' ').replace(/\s+/g, ' ').trim() : '';
    const needed = isLarge(node, meant(style['font-size'] ?? '', names)) ? LARGE : READABLE;
    const ratio = node.kind !== 'embed' && words && color && back ? contrast(color, back) : null;
    if (ratio && ratio < needed) found.push({ id: node.id, words, ratio, needed });
    for (const child of node.children) visit(child, { color, back });
  };
  visit(root, { color: colors.ink, back: colors.paper });
  return found;
}

/** Their words, shortened. */
export const hardToRead = (...about: Parameters<typeof hardParts>): string[] =>
  hardParts(...about).map(({ words }) => (words.length > 40 ? words.slice(0, 39).trimEnd() + '…' : words));

/** What is hard to read on a page in a theme, or an empty text. */
export const readingNoteOf = (...about: Parameters<typeof hardToRead>) => readingNote(hardToRead(...about));

/** `“Our story”, “Contact” and 3 more are hard to read on their background.` Empty when all can be read. */
export function readingNote(texts: string[]): string {
  if (!texts.length) return '';
  const named = texts.slice(0, 3).map((text) => `“${text}”`);
  const more = texts.length - named.length;
  const last = more ? t('pages.readable.more', { more }) : named.pop();
  return t('pages.readable.hard_to_read_against_the', { value: named.length ? t('pages.readable.and_are', { named: named.join(', '), last }) : t('pages.readable.is', { last }) });
}
