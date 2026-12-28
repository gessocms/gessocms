import { embedOf } from '../../canvas/embed';
import { clipUtf8 } from '../../layers/basics';
import type { Node, NodeId, Op } from '../../state';
import { host } from './host';
import { t } from '../../words';

export const HEADING_LEVELS = [1, 2, 3, 4, 5, 6] as const;
export type HeadingLevel = (typeof HEADING_LEVELS)[number];
export function isHeadingLevel(v: unknown): v is HeadingLevel {
  return HEADING_LEVELS.some((n) => n === v);
}

const HREF_CHARS = /[\s\u0000-\u001f\u007f<>"'\\]/;

/** Same schemes as `gesso_core::changes::looks_like_href`. */
export function isSafeHref(s: string): boolean {
  if (!s || HREF_CHARS.test(s) || s.length > 2048) return false;
  const l = s.toLowerCase();
  return (
    l.startsWith('https://') ||
    l.startsWith('http://') ||
    l.startsWith('mailto:') ||
    l.startsWith('tel:') ||
    (s.startsWith('/') && !s.startsWith('//')) ||
    s.startsWith('#')
  );
}

export function hrefError(s: string): string | null {
  if (!s.trim()) return t('panels.design.content.enter_a_url');
  if (!isSafeHref(s.trim())) return t('panels.design.content.use_https_mailto_tel_a');
  return null;
}

/** Code from another service that an owner let in, by its id. Twin of `code_embed_id` in gesso-render. */
export const isCodeEmbed = (href: unknown): href is string => typeof href === 'string' && /^code:[0-9A-HJKMNP-TV-Z]{26}$/.test(href);

/** Why visitors will not see an embed with this address, or null. */
export function embedError(href: string): string | null {
  if (!href.trim() || embedOf(href) || isCodeEmbed(href)) return null;
  return t('panels.design.content.this_cannot_be_embedded_so');
}

/** Public path for an internal page. Empty slug is the home page. */
export function pageHref(slug: string): string {
  return slug ? `/${slug}` : '/';
}

export type PageChoice = { id: string; title: string; slug: string };

function isPageChoice(v: unknown): v is PageChoice {
  const { isRecord } = host();
  return (
    isRecord(v) &&
    typeof v.id === 'string' &&
    typeof v.title === 'string' &&
    typeof v.slug === 'string'
  );
}

export function pagesFromList(data: unknown): PageChoice[] {
  const { isRecord } = host();
  if (!isRecord(data) || !Array.isArray(data.pages)) return [];
  const out: PageChoice[] = [];
  for (const row of data.pages) {
    if (!isPageChoice(row)) continue;
    out.push({ id: row.id, title: row.title, slug: row.slug });
  }
  return out;
}

function nextAfter(data: unknown): string | undefined {
  const { isRecord } = host();
  return isRecord(data) && typeof data.next_after === 'string' && data.next_after
    ? data.next_after
    : undefined;
}

/** Walk `/pages` until `next_after` is null so the inspector can pick any page. */
export async function loadAllPages(
  siteId: string,
  get: (url: string) => Promise<unknown> = (url) => fetch(url).then((r) => r.json()),
): Promise<PageChoice[]> {
  const all: PageChoice[] = [];
  let after: string | undefined;
  do {
    const q = after ? `?after=${encodeURIComponent(after)}` : '';
    const data = await get(`/api/editor/sites/${encodeURIComponent(siteId)}/pages${q}`);
    all.push(...pagesFromList(data));
    after = nextAfter(data);
  } while (after);
  return all;
}

function currentProp(id: NodeId, prop: string): unknown {
  const { store, findNode } = host();
  const page = store.getState().page;
  if (!page) return undefined;
  const node = findNode(page.root, id);
  if (!node) return undefined;
  return Object.hasOwn(node.props, prop) ? Reflect.get(node.props, prop) : undefined;
}

/** One undoable content write. Empty string unsets optional props. */
export function applyContent(ops: Op[]): void {
  if (!ops.length) return;
  host().store.apply(ops);
}

/** What an address leads to, as a map or video says it. */
const SHOWN: Record<string, string> = { maps: 'map', youtube: 'film', vimeo: 'film', calendly: 'booking' };

export function applyHref(id: NodeId, href: string): string | null {
  const next = href.trim();
  const err = hrefError(next);
  if (err) return err;
  if (currentProp(id, 'href') === next) return null;
  const shows = SHOWN[embedOf(next)?.provider ?? ''];
  const other = shows && currentProp(id, 'shows') && currentProp(id, 'shows') !== shows;
  applyContent([{ op: 'set', id, prop: 'href', value: next }, ...(other ? [{ op: 'set', id, prop: 'shows', value: shows } as Op] : [])]);
  return null;
}

/** What one entry of a box is called. Without a name nothing is offered. */
export function applyEntries(id: NodeId, word: string): void {
  const next = word.replace(/[<>&]/g, '').replace(/\s+/g, ' ').trimStart();
  if ((currentProp(id, 'repeats') ?? '') === next) return;
  applyContent([next ? { op: 'set', id, prop: 'repeats', value: next } : { op: 'unset', id, prop: 'repeats' }]);
}

export function applyAlt(id: NodeId, alt: string): void {
  if (currentProp(id, 'alt') === alt) return;
  applyContent([{ op: 'set', id, prop: 'alt', value: alt }]);
}

export function applyText(id: NodeId, prop: 'text' | 'label', value: string): void {
  if (currentProp(id, prop) === value) return;
  const ops: Op[] = [{ op: 'set', id, prop, value }];
  const { store, findNode, withTarget } = host();
  const node = findNode(store.getState().page!.root, id);
  applyContent([...((node && withTarget?.(node, ops)) ?? ops)]);
}

/** Formatted text is kept whole or not at all: cut short, it would end inside a table or link. */
export function applyRich(id: NodeId, html: string): string | null {
  if (clipUtf8(html) !== html) return t('panels.design.content.this_block_is_full_move');
  applyText(id, 'text', html);
  return null;
}

/** The words of a heading with formatting, for a field that shows no formatting. */
export function wordsOf(html: string): string {
  const { body } = new DOMParser().parseFromString(html, 'text/html');
  for (const br of body.querySelectorAll('br')) br.replaceWith('\n');
  return body.textContent ?? '';
}

/** Words typed in that field. They replace the formatted ones. */
export function applyWords(node: Node & { kind: 'heading' }, value: string): void {
  if (wordsOf(node.props.text) === value) return;
  applyContent([
    { op: 'set', id: node.id, prop: 'text', value },
    { op: 'unset', id: node.id, prop: 'rich' },
  ]);
}

/** Turn plain text into formatted text that reads the same. */
export function startRich(node: Node & { kind: 'text' }): void {
  const value = node.props.text.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
  applyContent([
    { op: 'set', id: node.id, prop: 'text', value },
    { op: 'set', id: node.id, prop: 'rich', value: true },
  ]);
}

export function applyLevel(id: NodeId, level: HeadingLevel): void {
  if (currentProp(id, 'level') === level) return;
  applyContent([{ op: 'set', id, prop: 'level', value: level }]);
}

/** A picture that says nothing is passed over by screen readers. */
export function applyDecoration(id: NodeId, only: boolean): void {
  applyContent(only
    ? [{ op: 'set', id, prop: 'decorative', value: true }, { op: 'set', id, prop: 'alt', value: '' }]
    : [{ op: 'unset', id, prop: 'decorative' }]);
}

export function selectedKind(node: Node | undefined): 'image' | 'link' | 'button' | 'heading' | 'embed' | null {
  if (!node) return null;
  switch (node.kind) {
    case 'image':
    case 'link':
    case 'button':
    case 'heading':
    case 'embed':
      return node.kind;
    default:
      return null;
  }
}
