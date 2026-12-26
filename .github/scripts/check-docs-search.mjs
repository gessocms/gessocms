// Look for words in the docs as the search box does, in the site that `zola build` wrote.
//
//     node .github/scripts/check-docs-search.mjs [docs-site/public]
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { find, pagesOf } from '../../docs-site/static/find.mjs';

const dir = process.argv[2] ?? 'docs-site/public';
const topics = readFileSync(join(dir, 'topics/index.html'), 'utf8');
const pages = pagesOf(JSON.parse(readFileSync(join(dir, 'search_index.en.json'), 'utf8')), topics);
const wrong = [];

// Every heading leads to its own section, however far down the page it is.
const known = new Set(pages.flatMap(({ parts }) => parts.map(({ url }) => url)));
const headings = [...topics.matchAll(/href="?([^"\s>]+#[^"\s>]+)/g)].map(([, url]) => url);
for (const url of headings) if (url.startsWith('http') && !known.has(url)) wrong.push(`no section for ${url}`);
if (headings.length < 100) wrong.push(`only ${headings.length} headings in the list of topics`);

const expected = {
  'another server': '/run/move/',
  'delete everything': '/run/close/#delete-everything',
  gesso_secret: '/run/security/#secrets-at-rest',
  'read-only': '/run/close/#what-the-switches-do',
  '<main>': '/run/',
  wordpress: '/run/wordpress/',
  'swap a picture': '/write/swap-a-picture/',
};
for (const [words, end] of Object.entries(expected)) {
  const found = find(pages, words);
  if (!found.some(({ url }) => url.includes(end))) wrong.push(`“${words}” does not lead to ${end}: ${found.map(({ url }) => url).join(' ') || 'nothing'}`);
}
if (pages.some(({ parts }) => parts.some(({ text }) => /&(lt|gt|amp|quot|#\w+);/.test(text)))) wrong.push('an excerpt shows signs such as &lt; as they are written in HTML');
console.log([...wrong, `${headings.length} headings, ${Object.keys(expected).length} searches, ${wrong.length} wrong`].join('\n'));
process.exit(wrong.length ? 1 : 0);
