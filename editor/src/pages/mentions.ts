const MAX_SHOWN = 5;

/** The name being typed after an @ that starts a word, and where that @ is. */
export function mentionAt(text: string, caret: number): { start: number; query: string } | undefined {
  const found = /(?:^|[^\p{L}\p{N}_@])@([^@\n]{0,60})$/u.exec(text.slice(0, caret));
  if (!found) return undefined;
  return { start: caret - found[1].length - 1, query: found[1] };
}

/** People whose name, or a later part of it, starts with the query. */
export function matching(names: readonly string[], query: string): string[] {
  const wanted = query.toLocaleLowerCase();
  return names
    .filter((name) => {
      const lower = name.toLocaleLowerCase();
      return lower !== wanted.trimEnd() && (lower.startsWith(wanted) || (wanted && lower.includes(' ' + wanted)));
    })
    .slice(0, MAX_SHOWN);
}

/** Whether the name is there in full already, so that a key should do what it always does. */
export const isNamed = (names: readonly string[], query: string): boolean =>
  names.some((name) => name.toLocaleLowerCase() === query.trimEnd().toLocaleLowerCase());

/** The text with the @ and what follows replaced by the chosen name. */
export function insertMention(text: string, caret: number, name: string): { text: string; caret: number } {
  const at = mentionAt(text, caret);
  if (!at) return { text, caret };
  const before = text.slice(0, at.start) + '@' + name + ' ';
  return { text: before + text.slice(caret).trimStart(), caret: before.length };
}
