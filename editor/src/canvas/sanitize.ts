import { BLOCKS, richNodes, RULES } from './rich';
import { publishedUrl } from './url';

/** Text edited on the canvas, with only what publishing keeps. No embed is edited there. */
export function sanitizeInline(input: string): string {
  const box = document.createElement('div');
  box.append(richNodes(input, { rules: RULES, blocks: BLOCKS, publishedUrl, embedOf: () => null }));
  return box.innerHTML.replace(/&nbsp;/g, '\u00a0');
}
