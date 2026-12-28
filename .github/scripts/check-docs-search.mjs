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

// Questions as people without a technical background type them: the page is one of the first three.
const questions = readFileSync(new URL('./docs-questions.txt', import.meta.url), 'utf8').split('\n').filter((line) => line.trim() && !line.startsWith('#'));
const paths = new Set(pages.map(({ url }) => new URL(url).pathname));
let first = 0;
for (const line of questions) {
  const [words, answers = ''] = line.split('|').map((side) => side.trim());
  const wanted = answers.split(/\s+/).map((path) => `/${path}/`);
  for (const path of wanted) if (!paths.has(path)) wrong.push(`“${words}” names ${path}, which is not a page`);
  const found = find(pages, words).slice(0, 3).map(({ url }) => new URL(url).pathname);
  if (wanted.includes(found[0])) first += 1;
  if (!found.some((path) => wanted.includes(path))) wrong.push(`“${words}” does not lead to ${wanted.join(' or ')}: ${found.join(' ') || 'nothing'}`);
}
if (questions.length < 50) wrong.push(`only ${questions.length} questions`);

if (pages.some(({ parts }) => parts.some(({ text }) => /&(lt|gt|amp|quot|#\w+);/.test(text)))) wrong.push('an excerpt shows signs such as &lt; as they are written in HTML');
console.log([...wrong, `${headings.length} headings, ${Object.keys(expected).length} searches, ${questions.length} questions (${first} with the right page first), ${wrong.length} wrong`].join('\n'));
process.exit(wrong.length ? 1 : 0);
