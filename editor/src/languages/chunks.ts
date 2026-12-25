/** What the AI may be asked for at once: `MAX_TEXTS` and `MAX_TEXT` in ai/ask.rs, with room for what each text needs around it. */
const MOST = 60;
const BYTES = 40_000;

const size = new TextEncoder();

/** `texts` in groups that fit into one question. One that never fits is left out. */
export function chunks<T extends { text: string }>(texts: T[]): T[][] {
  const out: T[][] = [];
  let room = 0;
  for (const one of texts) {
    const bytes = size.encode(one.text).length;
    if (bytes > BYTES) continue;
    if (!out.length || bytes > room || out.at(-1)!.length === MOST) {
      out.push([]);
      room = BYTES;
    }
    out.at(-1)!.push(one);
    room -= bytes;
  }
  return out;
}
