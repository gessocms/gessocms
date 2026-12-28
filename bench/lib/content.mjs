// The same posts for every system, made from a fixed seed. The words are made
// up, so nothing in here has an author. Text only: no system gets an advantage
// or a handicap from how it treats pictures.
import { mkdirSync, writeFileSync } from "node:fs";

export const POSTS = 500;
const DAY = 86_400_000;
export const LIST = 10;

const SYLLABLES = "ba be bi bo da de di do fa fe fi ga go ka ke ki ko la le li lo ma me mi mo na ne ni no pa pe pi ra re ri ro sa se si so ta te ti to va ve vi vo".split(" ");

function numbers(seed) {
  // mulberry32
  return () => {
    seed = (seed + 0x6d2b79f5) | 0;
    let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/** `more` are further ones, which come online while the systems are measured. */
export function posts(count = POSTS, more = 0) {
  const next = numbers(4848);
  const pick = (n) => Math.floor(next() * n);
  const words = Array.from({ length: 1200 }, () =>
    Array.from({ length: 1 + pick(3) }, () => SYLLABLES[pick(SYLLABLES.length)]).join(""));
  const sentence = (from, to) => {
    const text = Array.from({ length: from + pick(to - from) }, () => words[pick(words.length)]).join(" ");
    return text[0].toUpperCase() + text.slice(1);
  };
  const paragraph = () => Array.from({ length: 3 + pick(4) }, () => `${sentence(6, 18)}.`).join(" ");
  const start = Date.UTC(2024, 0, 1, 9);
  // One a day, or more often: none may lie in the future, where some systems hide it.
  const step = Math.min(DAY, Math.floor((900 * DAY) / count));
  // Sorting by title is sorting by number, also with those that come later.
  const digits = Math.max(4, String(count + 1000).length);
  return Array.from({ length: count + more }, (_, i) => {
    const number = String(i + 1).padStart(digits, "0");
    const blocks = [];
    for (let part = 0; part < 4; part++) {
      if (part) blocks.push({ kind: "h2", text: sentence(2, 5) });
      for (let p = 0; p < 3; p++) blocks.push({ kind: "p", text: paragraph() });
    }
    // The checks look for this, so that a page without its text does not count.
    blocks.push({ kind: "p", text: `End of post ${number}.` });
    return {
      number,
      slug: `post-${number}`,
      title: `Post ${number} ${sentence(3, 7)}`,
      summary: `${sentence(10, 20)}.`,
      date: new Date(start + i * step).toISOString(),
      blocks,
      html: blocks.map((b) => `<${b.kind}>${b.text}</${b.kind}>`).join("\n"),
    };
  });
}

/** Write what the setups read. Returns the posts, and those that come later. */
export function write(folder, count, more) {
  mkdirSync(folder, { recursive: true });
  const all = posts(count, more);
  const first = all.slice(0, count);
  writeFileSync(`${folder}/posts.json`, JSON.stringify(first));
  return { first, later: all.slice(count) };
}
