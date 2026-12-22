import { Marked } from 'marked';

const marked = new Marked({
  gfm: true,
  extensions: [
    {
      name: 'mark',
      level: 'inline',
      start: (src) => src.indexOf('=='),
      tokenizer(src) {
        const found = /^==(?=\S)([^\n]*?\S)==(?!=)/.exec(src);
        return found ? { type: 'mark', raw: found[0], tokens: this.lexer.inlineTokens(found[1]) } : undefined;
      },
      renderer(token) {
        return `<mark>${this.parser.parseInline(token.tokens ?? [])}</mark>`;
      },
    },
  ],
});

/** HTML for pasted Markdown. It is cleaned like any other pasted HTML. */
export function markdownToHtml(text: string): string {
  // Settings at the top of a file belong to the program that wrote it.
  const body = text.replace(/\r\n?/g, '\n').replace(/^---\n[\s\S]*?\n---(\n|$)/, (front) => (/^[\w-]+:/m.test(front) ? '' : front));
  return marked.parse(body, { async: false });
}
