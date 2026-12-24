// A blog from its starter: checked, previewed and published in the editor, then read like a visitor.
import type { Browser } from 'playwright-core';
import { call, withSite } from './parity.ts';

type Collection = { id: string; slug: string };
type Checks = { live: string | null; findings: { code: string; level: string }[] };

export function readBlog(browser: Browser, bin: string) {
  return withSite(browser, bin, 'blog', async ({ base, editor, visitor, pages }) => {
    const status = async (path: string) => (await fetch(base + path, { redirect: 'manual' })).status;
    const post = '/blog/the-list-on-the-fridge/';
    // The samples wait for the first page.
    const before = await status(post);

    const home = pages.find((page) => !page.slug)!;
    await editor.goto(`${base}/editor/?page=${home.id}`);
    await editor.getByRole('button', { name: 'Publish', exact: true }).click();
    const review = editor.getByRole('dialog', { name: 'Put this page online' });
    const [preview] = await Promise.all([
      editor.context().waitForEvent('page'),
      review.getByRole('link', { name: 'See the finished page' }).click(),
    ]);
    const previewed = await preview.getByRole('heading', { level: 3 }).allInnerTexts();
    await preview.close();
    // What the example wrote stays offline until somebody chooses it.
    const samples = review.getByRole('group', { name: 'Also publish' }).getByRole('checkbox', { name: /still from the example/i });
    const offered = await samples.evaluateAll((all) => all.map((one) => (one as HTMLInputElement).checked));
    for (const one of await samples.all()) await one.check();
    await review.getByRole('button', { name: 'Publish', exact: true }).click();
    await editor.locator('.live-card').getByText(/^Published/).first().waitFor();
    for (const page of pages) if (page.slug) await call(editor, 'POST', `/api/editor/pages/${page.id}/publish`);

    await visitor.goto(base);
    await visitor.getByRole('link', { name: 'The list on the fridge' }).click();
    const title = await visitor.getByRole('heading', { level: 1 }).innerText();
    await visitor.getByRole('link', { name: 'Tomas Reyes' }).first().click();
    const author = { path: new URL(visitor.url()).pathname, posts: await visitor.getByRole('heading', { level: 3 }).allInnerTexts() };

    // A new post is checked and shown before anybody else can see it.
    const { sites } = await call<{ sites: { id: string }[] }>(editor, 'GET', '/api/editor/sites');
    const site = `/api/editor/sites/${sites[0].id}`;
    const { collections } = await call<{ collections: Collection[] }>(editor, 'GET', `${site}/collections`);
    const posts = `/api/editor/collections/${collections.find((c) => c.slug === 'posts')!.id}/items`;
    const data = { title: 'Mending a cup', body: '<p>See <a href="/no-such-page">this</a>.</p>' };
    const draft = await call<{ id: string }>(editor, 'POST', posts, { data });
    const { live, findings } = await call<Checks>(editor, 'GET', `/api/editor/items/${draft.id}/checks`);
    await editor.goto(`${base}/api/editor/items/${draft.id}/preview`);
    const item = {
      live,
      codes: findings.map((found) => found.code),
      shown: await editor.getByRole('heading', { level: 1 }).innerText(),
      public: await status('/blog/mending-a-cup/'),
    };
    await editor.goto(`${base}/editor/`);
    await call(editor, 'POST', `/api/editor/items/${draft.id}/publish`);

    // Enough posts for a second page.
    for (let i = 1; i <= 8; i++) await call(editor, 'POST', posts, { status: 'published', data: { title: `Short note ${i}` } });
    await visitor.goto(`${base}/blog/`);
    const pager = visitor.getByRole('navigation', { name: 'Pages' });
    await pager.getByRole('link', { name: 'Next' }).focus();
    await visitor.keyboard.press('Enter');
    await visitor.waitForURL('**/blog/page/2/');
    const second = {
      current: await pager.locator('[aria-current="page"]').innerText(),
      posts: await visitor.getByRole('heading', { level: 2 }).count(),
    };

    // The owner asks for a search file.
    await editor.goto(`${base}/editor/?tab=${encodeURIComponent('Site settings')}`);
    const without = await status('/search.json');
    await editor.getByLabel('Publish a search file').check();
    await editor.getByRole('button', { name: 'Save changes' }).click();
    await editor.getByRole('status').filter({ hasText: 'Settings saved.' }).waitFor();
    const search = await (await fetch(`${base}/search.json`)).json() as { pages: string[][] };
    return { before, samples: offered, previewed, title, author, item, second, without, found: search.pages.map(([url]) => url).filter((url) => url === '/blog/mending-a-cup/') };
  });
}
