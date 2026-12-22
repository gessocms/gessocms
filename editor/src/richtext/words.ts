import type { Node } from 'prosemirror-model';

/** Words a minute, as in the reading time shown on published pages. */
const SPEED = 228;
/** Scripts that put no spaces between words. */
const RUN_TOGETHER = /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Thai}\p{Script=Lao}\p{Script=Khmer}\p{Script=Myanmar}]/u;
const segmenter = typeof Intl.Segmenter === 'function' ? new Intl.Segmenter(undefined, { granularity: 'word' }) : null;

export function countWords(text: string): number {
  let n = 0;
  for (const word of text.split(/\s+/)) {
    if (!/[\p{L}\p{N}]/u.test(word)) continue;
    n += segmenter && RUN_TOGETHER.test(word) ? [...segmenter.segment(word)].filter((s) => s.isWordLike).length : 1;
  }
  return n;
}

const known = new WeakMap<Node, number>();

/** Words in the document. Blocks that did not change are not counted again. */
export function wordsIn(doc: Node): number {
  let n = 0;
  doc.descendants((node) => {
    if (!node.isTextblock) return true;
    let words = known.get(node);
    if (words === undefined) known.set(node, (words = countWords(node.textBetween(0, node.content.size, ' ', ' '))));
    n += words;
    return false;
  });
  return n;
}

export const minutesToRead = (words: number) => Math.max(1, Math.ceil(words / SPEED));
