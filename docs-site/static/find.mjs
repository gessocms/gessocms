/** Finds words in the docs: which section of which page, and the text around them. */

const SIGNS = { lt: '<', gt: '>', quot: '"', apos: "'", nbsp: ' ', amp: '&' };
const plain = (text) => String(text || '').replace(/&(#x?[0-9a-f]+|[a-z]+);/gi, (all, name) => {
  if (name[0] !== '#') return SIGNS[name.toLowerCase()] || all;
  const code = /^#x/i.test(name) ? parseInt(name.slice(2), 16) : parseInt(name.slice(1), 10);
  return code <= 0x10ffff ? String.fromCodePoint(code) : all;
});

const part = (url, title, text) => ({ url, title, text: text.replace(/\s+/g, ' ').trim(), low: (title + ' ' + text).toLowerCase().replace(/\s+/g, ' '), head: title.toLowerCase() });

/**
 * The pages of the index of Zola, each cut into its sections. `topics` is the page that lists every heading
 * in the order of the text, because the index does not say what is a heading.
 */
export function pagesOf(index, topics) {
  const headings = {};
  for (const [, url, page, title] of topics.matchAll(/<a href="?(([^"#\s>]+)#[^"\s>]+)"?>([^<]+)<\/a>/g)) (headings[page] ||= []).push({ url, title: plain(title).trim() });
  return index.map((page) => {
    const body = '\n' + plain(page.body) + '\n';
    const parts = [];
    let [from, at, open] = [0, 0, { url: page.url, title: '' }];
    for (const heading of headings[page.url] || []) {
      const next = body.indexOf('\n' + heading.title + '\n', at);
      if (next < 0) continue;
      parts.push(part(open.url, open.title, body.slice(from, next)));
      at = next + 1;
      from = at + heading.title.length;
      open = heading;
    }
    parts.push(part(open.url, open.title, body.slice(from)));
    const title = plain(page.title);
    return { title, name: title.toLowerCase(), about: plain(page.description).toLowerCase(), path: String(page.path || '').toLowerCase(), low: body.toLowerCase(), parts };
  });
}

/** One for a word that is there, up to two for one that is there often. */
const often = (text, word) => {
  const times = Math.min(text.split(word).length - 1, 5);
  return times && 1 + (times - 1) / 4;
};

function excerpt(text, words) {
  const low = text.toLowerCase();
  const at = [words.join(' '), ...words].map((word) => low.indexOf(word)).find((found) => found >= 0) ?? 0;
  const start = Math.max(0, at - 40);
  return (start ? '…' : '') + text.slice(start, start + 140) + (start + 140 < text.length ? '…' : '');
}

/** The eight best places for what somebody typed, one for each page. All words have to be on the page. */
export function find(pages, query) {
  const words = query.toLowerCase().trim().split(/\s+/).filter(Boolean);
  if (!words.length) return [];
  const phrase = words.join(' ');
  const hits = [];
  for (const page of pages) {
    let score = 0;
    for (const word of words) {
      const worth = page.name.includes(word) ? 8 : page.path.includes(word) ? 5 : page.about.includes(word) ? 4 : page.low.includes(word) ? 1 : 0;
      if (!worth) { score = 0; break; }
      score += worth;
    }
    if (!score) continue;
    if (page.name === phrase) score += 12;
    let [best, most] = [page.parts[0], 0];
    for (const one of page.parts) {
      const here = words.reduce((sum, word) => sum + (one.head.includes(word) ? 4 : 0) + often(one.low, word), 0)
        + (one.head.includes(phrase) ? 6 : 0) + 3 * often(one.low, phrase);
      if (here > most) [best, most] = [one, here];
    }
    // Whoever types the name of a page wants its beginning.
    if (words.every((word) => page.name.includes(word))) best = page.parts[0];
    hits.push({ url: best.url, title: page.title, section: best.title, snippet: excerpt(best.text || best.title, words), score: score + most });
  }
  return hits.sort((a, b) => b.score - a.score).slice(0, 8);
}
