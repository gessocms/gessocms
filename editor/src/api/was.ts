/**
 * What a text said before an edit, as the part that the edit replaced. With it the server can put the
 * paragraphs of two people together: see `Was` in gesso-core, src/paragraphs.rs.
 */
export interface Was {
  /** How many characters of the new text stood there already, from its start and from its end. */
  start: number;
  end: number;
  text: string;
}

/** Above this the text itself is as good as new, and the request would get too large. */
const MAX = 64 * 1024;

const cutsPair = (text: string, at: number) => /[\ud800-\udbff]/.test(text[at - 1] ?? '') && /[\udc00-\udfff]/.test(text[at] ?? '');

export function wasOf(before: string, now: string): Was | undefined {
  const most = Math.min(before.length, now.length);
  let start = 0;
  while (start < most && before[start] === now[start]) start++;
  if (cutsPair(before, start) || cutsPair(now, start)) start--;
  let end = 0;
  while (end < most - start && before[before.length - 1 - end] === now[now.length - 1 - end]) end++;
  if (cutsPair(before, before.length - end) || cutsPair(now, now.length - end)) end--;
  const text = before.slice(start, before.length - end);
  return text.length > MAX ? undefined : { start, end, text };
}

export const beforeOf = ({ start, end, text }: Was, now: string): string => now.slice(0, start) + text + now.slice(now.length - end);

/** The later one of two edits of one text, which now stands for both of them. */
export function joinWas(first: Was | undefined, was: string, now: string): Was | undefined {
  return first && wasOf(beforeOf(first, was), now);
}
