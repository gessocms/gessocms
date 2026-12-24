export interface Part {
  kind: 'same' | 'was' | 'now';
  text: string;
}

/** Beyond this many different words, comparing each with each takes too long to be worth it. */
const MAX_WORDS = 4000;

const words = (text: string) => text.match(/\s+|[^\s]+/g) ?? [];

/**
 * What became of a text, word by word, in reading order. What both have at the
 * start and the end is set aside first, so an edit in a long article is cheap.
 */
export const textDiff = (before: string, after: string): Part[] => tokenDiff(words(before), words(after));

/** The same for texts that were cut into pieces already. */
export function tokenDiff(a: string[], b: string[]): Part[] {
  let head = 0;
  while (head < a.length && head < b.length && a[head] === b[head]) head++;
  let tail = 0;
  while (tail < a.length - head && tail < b.length - head && a[a.length - 1 - tail] === b[b.length - 1 - tail]) tail++;
  const out: Part[] = [];
  const add = (kind: Part['kind'], text: string) => {
    if (!text) return;
    const last = out.at(-1);
    if (last?.kind === kind) last.text += text;
    else out.push({ kind, text });
  };
  add('same', a.slice(0, head).join(''));
  const [was, now] = [a.slice(head, a.length - tail), b.slice(head, b.length - tail)];
  if (was.length * now.length > MAX_WORDS ** 2 / 4) {
    add('was', was.join(''));
    add('now', now.join(''));
  } else {
    middle(was, now, add);
  }
  add('same', a.slice(a.length - tail).join(''));
  return tidy(out);
}

/** The longest words in common, from the usual table. */
function middle(a: string[], b: string[], add: (kind: Part['kind'], text: string) => void): void {
  const width = b.length + 1;
  const table = new Uint32Array((a.length + 1) * width);
  for (let i = a.length - 1; i >= 0; i--) {
    for (let j = b.length - 1; j >= 0; j--) {
      table[i * width + j] =
        a[i] === b[j] ? table[(i + 1) * width + j + 1] + 1 : Math.max(table[(i + 1) * width + j], table[i * width + j + 1]);
    }
  }
  let [i, j] = [0, 0];
  while (i < a.length || j < b.length) {
    if (i < a.length && j < b.length && a[i] === b[j]) {
      add('same', a[i++]);
      j++;
    } else if (i < a.length && (j === b.length || table[(i + 1) * width + j] >= table[i * width + j + 1])) {
      add('was', a[i++]);
    } else {
      add('now', b[j++]);
    }
  }
}

/** A lone space between two changes belongs to them: "one two" reads better than "one" "two". */
function tidy(parts: Part[]): Part[] {
  const out: Part[] = [];
  let was = '';
  let now = '';
  const flush = () => {
    if (was) out.push({ kind: 'was', text: was });
    if (now) out.push({ kind: 'now', text: now });
    was = now = '';
  };
  parts.forEach((part, i) => {
    if (part.kind === 'was') was += part.text;
    else if (part.kind === 'now') now += part.text;
    else if ((was || now) && i < parts.length - 1 && !part.text.trim() && !part.text.includes('\n')) {
      was += part.text;
      now += part.text;
    } else {
      flush();
      out.push(part);
    }
  });
  flush();
  return out;
}

/** The same with long unchanged stretches left out, for texts of many pages. */
export function shorten(parts: Part[], around = 160): Part[] {
  return parts.map((part, i) => {
    if (part.kind !== 'same' || part.text.length <= around * 2 + 20) return part;
    const start = i === 0 ? '' : part.text.slice(0, around).replace(/\S*$/, '');
    const end = i === parts.length - 1 ? '' : part.text.slice(-around).replace(/^\S*/, '');
    return { kind: 'same', text: `${start}…${end}` };
  });
}
