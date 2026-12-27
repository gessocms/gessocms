// A blog from its starter: pages for posts and authors, drafts checked and previewed, a paged list, a search file.
import { join, resolve } from 'node:path';
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { readBlog } from '../support/blog.ts';
import { engine } from '../support/engine.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

test('a blog goes from its starter to readers', { timeout: 120_000 }, async ({ app }) => {
  await app.open('/healthz');
  const browser = surfaceOf(engine)?.context().browser();
  if (!browser) throw new Error('no live browser');
  const blog = await readBlog(browser, BIN);
  expect(blog.before).toBe(404);
  expect(blog.samples).toEqual(Array(8).fill(false));
  expect(blog.previewed.slice(0, 3)).toEqual([
    'How to stop a chair from wobbling',
    'The list on the fridge',
    'Repair it or let it go?',
  ]);
  expect(blog.title).toBe('The list on the fridge');
  expect(blog.author).toEqual({ path: '/authors/tomas-reyes/', posts: ['The list on the fridge'] });
  expect(blog.item).toEqual({
    live: null,
    // The line of the example below every page is asked about once, with the first page that goes online.
    codes: ['link_missing', 'description', 'social_image'],
    shown: 'Mending a cup',
    public: 404,
  });
  // Pages behind the first are counted from the oldest post, and the last one says so.
  expect(blog.second).toEqual({ current: 'Oldest', posts: 2 });
  expect(blog.without).toBe(404);
  expect(blog.found).toEqual(['/blog/mending-a-cup/']);
});
