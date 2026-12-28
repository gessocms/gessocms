import { embedOf } from '../canvas/embed';
import { BLOCKS, richNodes, RULES } from '../canvas/rich';
import { publishedUrl } from '../canvas/url';
import { t } from '../words';

/** What somebody puts into a text beside its words. The server counts the same: `lacking` in gesso-core/src/languages.rs. */
const PLACED = {
  gallery: '[data-gallery]',
  picture: 'img',
  button: '[data-button]',
  video: 'video',
  audio: 'audio',
  file: 'figure>a[href^="/media/"]:not(:has(img))',
  embed: '[data-embed]',
  table: 'table',
  callout: 'aside',
  fold: 'details',
  code: 'pre',
} as const;
type Placed = keyof typeof PLACED;
const KINDS = Object.keys(PLACED) as Placed[];
const ANY = Object.values(PLACED).join();

/** Kinds of blocks, and how many of each. */
export type Lack = [kind: Placed, count: number][];

const read = (html: string) => Object.assign(document.createElement('template'), { innerHTML: html }).content;

/** The blocks that the text of the original has and `own` has not. */
export function lacking(original: string, own: string): Lack {
  const [first, now] = [read(original), read(own)];
  return KINDS.flatMap((kind) => {
    const gone = first.querySelectorAll(PLACED[kind]).length - now.querySelectorAll(PLACED[kind]).length;
    return gone > 0 ? [[kind, gone] as const] : [];
  }) as Lack;
}

/** Whether nobody has written or put anything there. */
export function isBlank(html: string): boolean {
  const text = read(html);
  return !text.textContent!.trim() && !text.querySelector(ANY) && !text.querySelector('hr');
}

/** `1 gallery, 3 pictures and 1 button` */
export function lackText(lack: Lack): string {
  const words: Record<Placed, (count: number) => string> = {
    gallery: (count) => t('languages.blocks.gallery', { count }),
    picture: (count) => t('languages.blocks.picture', { count }),
    button: (count) => t('languages.blocks.button', { count }),
    video: (count) => t('languages.blocks.video', { count }),
    audio: (count) => t('languages.blocks.audio', { count }),
    file: (count) => t('languages.blocks.file', { count }),
    embed: (count) => t('languages.blocks.embed', { count }),
    table: (count) => t('languages.blocks.table', { count }),
    callout: (count) => t('languages.blocks.callout', { count }),
    fold: (count) => t('languages.blocks.fold', { count }),
    code: (count) => t('languages.blocks.code', { count }),
  };
  return new Intl.ListFormat(import.meta.env.LANGUAGE, { type: 'conjunction' }).format(lack.map(([kind, count]) => words[kind](count)));
}

const ADDRESSES = ['src', 'href', 'data-embed'];
const addresses = (el: Element) => [el, ...el.querySelectorAll('*')].flatMap((one) => ADDRESSES.flatMap((name) => one.getAttribute(name) ?? []));

/**
 * `own` with the blocks that only the original has, each after as many paragraphs as in the original.
 * What stands in `own` stays as it is.
 */
export function withBlocks(original: string, own: string): string {
  const [first, now] = [read(original), read(own)];
  const need = new Map<string, number>(lacking(original, own));
  const there = new Set([...now.querySelectorAll('*')].flatMap(addresses));
  const chosen = new Map<Element, Element>();
  for (const kind of KINDS) {
    const all = [...first.querySelectorAll(PLACED[kind])].map((el) => el.closest('figure') ?? el);
    // One with a picture or an address that is not here is surely missing.
    const outer = all.filter((el) => !el.parentElement?.closest(ANY));
    const sure = outer.filter((el) => addresses(el).some((at) => !there.has(at)));
    const rest = outer.filter((el) => !sure.includes(el));
    for (const el of [...sure, ...rest.reverse()]) {
      if (!((need.get(kind) ?? 0) > 0)) break;
      if (chosen.has(el)) continue;
      let top: Element = el;
      while (top.parentElement) top = top.parentElement;
      chosen.set(el, top);
      for (const [inside, selector] of Object.entries(PLACED)) {
        const count = el.querySelectorAll(selector).length + Number(el.matches(selector));
        if (count) need.set(inside, (need.get(inside) ?? 0) - count);
      }
    }
  }
  const isWords = (node: Node) => !!node.textContent!.trim() && !(node instanceof Element && (node.matches(ANY) || node.matches('figure')));
  const spots = [...now.childNodes].filter(isWords);
  let before = 0;
  for (const node of [...first.childNodes]) {
    for (const [el, top] of chosen) {
      if (top !== node) continue;
      const copy = el.cloneNode(true) as Element;
      const block = el.localName === 'img' ? document.createElement('figure') : copy;
      if (block !== copy) block.append(copy);
      now.insertBefore(block, spots[before + Number(isWords(node))] ?? null);
    }
    if (isWords(node)) before++;
  }
  const box = document.createElement('div');
  box.append(now);
  return box.innerHTML;
}

/** The text of the original as visitors see it. For what comes from another service there is a card: nothing is loaded from there. */
export function drawn(html: string): string {
  const box = document.createElement('div');
  box.append(richNodes(html, { rules: RULES, blocks: BLOCKS, publishedUrl, embedOf }, ({ title }) =>
    Object.assign(document.createElement('div'), { className: 'lang-embed', textContent: title })));
  return box.innerHTML;
}
