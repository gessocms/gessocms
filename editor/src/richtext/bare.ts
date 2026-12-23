import { BLOCKS } from '../canvas/rich';

/** A text of one paragraph is kept without its tag: a text block on a page is that paragraph already. */
export const wrap = (html: string) => (html && !BLOCKS.test(html) ? `<p>${html}</p>` : html);
export function unwrap(html: string): string {
  const line = /^<p>([^]*)<\/p>$/.exec(html)?.[1];
  return line === undefined || BLOCKS.test(line) ? html : line;
}
