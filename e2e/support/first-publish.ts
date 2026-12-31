// What a new owner does first: publish an own post on a starter, plan the next one on a phone, and take one off the site again.
import type { Browser } from 'playwright-core';
import { call, withSite } from './parity.ts';

type Item = { id: string; state: string; path: string };
type Collection = { id: string; slug: string };

/** The first post of a person on the blog starter, whose pages and samples are all drafts. */
export function publishFirst(browser: Browser, bin: string) {
  return withSite(browser, bin, 'blog', async ({ base, editor, visitor }) => {
    const { sites } = await call<{ sites: { id: string }[] }>(editor, 'GET', '/api/editor/sites');
    const { collections } = await call<{ collections: Collection[] }>(editor, 'GET', `/api/editor/sites/${sites[0].id}/collections`);
    const posts = collections.find((c) => c.slug === 'posts')!.id;
    const write = (title: string) => call<Item>(editor, 'POST', `/api/editor/collections/${posts}/items`, { data: { title } });
    const open = async (id: string) => {
      await editor.goto(`${base}/editor/?item=${id}`);
      await editor.locator('.item-title textarea').waitFor();
    };
    const publish = editor.locator('.publish-split').getByRole('button', { name: 'Publish', exact: true });

    // The list goes out with the post. A page with texts of the example waits until somebody ticks it.
    const first = await write('Our first own post');
    await open(first.id);
    await publish.click();
    const ask = editor.getByRole('dialog', { name: 'Put this post online' });
    const too = ask.getByRole('group', { name: 'Also publish' }).locator('label');
    await too.first().waitFor();
    const offered = await too.allInnerTexts();
    const ticked = await too.locator('input').evaluateAll((all) => all.map((one) => (one as HTMLInputElement).checked));
    await too.filter({ hasText: 'Home page' }).locator('input').check();
    await ask.getByRole('button', { name: 'Publish', exact: true }).click();
    await editor.locator('.live-card').getByText('Published.').waitFor();
    await visitor.goto(base);
    const home = await visitor.getByRole('link', { name: 'Our first own post' }).count();
    const sample = await visitor.getByText('The list on the fridge').count();
    const list = (await visitor.goto(`${base}/blog/`))!.status();
    const listed = await visitor.getByRole('link', { name: 'Our first own post' }).count();

    // Planning the next one on a phone, with the keyboard, right where Publish is.
    await editor.setViewportSize({ width: 390, height: 844 });
    const next = await write('A post for next spring');
    await open(next.id);
    await editor.getByRole('button', { name: 'More ways to publish' }).focus();
    await editor.keyboard.press('Enter');
    await editor.getByRole('button', { name: 'Publish on a day you choose…', exact: true }).focus();
    await editor.keyboard.press('Enter');
    const plan = editor.getByRole('dialog').filter({ has: editor.locator('input[type="datetime-local"]') });
    await plan.locator('input[type="datetime-local"]').fill('2099-03-20T09:00');
    await plan.getByRole('button', { name: /^Schedule/ }).click();
    await editor.locator('.item-note').getByText('2099').waitFor();
    await editor.goto(`${base}/editor/?collection=${posts}`);
    await editor.getByRole('button', { name: /^Scheduled/ }).click();
    const row = editor.getByRole('grid', { name: /^Posts, 1 row/ });
    await row.getByRole('link', { name: 'A post for next spring' }).waitFor();
    const planned = (await row.innerText()).includes('2099');
    const fits = await editor.evaluate(() => document.documentElement.scrollWidth <= innerWidth);

    // Off the site, with another title and address, and back: the first address still leads there.
    await editor.setViewportSize({ width: 1280, height: 900 });
    const { path: was } = await call<Item>(editor, 'GET', `/api/editor/items/${first.id}`);
    await call(editor, 'POST', `/api/editor/items/${first.id}/unpublish`, {});
    const off = (await fetch(base + was)).status;
    await open(first.id);
    const saved = editor.waitForResponse((r) => r.request().method() === 'PATCH' && new URL(r.url()).pathname.endsWith(first.id));
    await editor.locator('.item-title textarea').fill('Another title');
    await saved;
    const kept = await editor.locator('#field-address').inputValue();
    const moved = editor.waitForResponse((r) => r.request().method() === 'PATCH' && new URL(r.url()).pathname.endsWith(first.id));
    await editor.locator('#field-address').fill('another-title');
    await moved;
    // Nobody sees it now, so the panel says where it will be.
    await publish.click();
    await editor.getByRole('dialog', { name: 'Put this post online' }).getByRole('button', { name: 'Publish', exact: true }).click();
    await editor.locator('.live-card').getByText('Published.').waitFor();
    await visitor.goto(base + was);
    return { offered, ticked, home, sample, list, listed, planned, fits, off, kept, leads: new URL(visitor.url()).pathname };
  });
}

/** A starter for one trade: its details and one press put the home page online. A site whose home page waits says so. */
export function openRestaurant(browser: Browser, bin: string, onlyMenu: boolean) {
  return withSite(browser, bin, 'restaurant', async ({ base, editor, visitor, pages }) => {
    await editor.setViewportSize({ width: 1440, height: 1000 });
    if (onlyMenu) await call(editor, 'POST', `/api/editor/pages/${pages.find(({ slug }) => slug === 'menu')!.id}/publish`, {});
    await editor.goto(`${base}/editor/`);
    const panel = editor.getByRole('region', { name: 'Put your site online' });
    const about = editor.locator('main').getByText(/^(Your home page is not online yet|Nobody can see your site yet|Your site is online, so far only on this computer)\./).first();
    await panel.getByLabel('Phone').waitFor();
    const before = await about.innerText();
    for (const [name, own] of [['Phone', '+49 221 555 0142'], ['Opening hours', 'Every day, 17:00 to 22:00'], ['Address', '7 Market Lane, Cologne']]) await panel.getByLabel(name, { exact: true }).fill(own);
    const go = panel.locator('.start-go button');
    const says = await go.innerText();
    await go.click();
    await editor.getByRole('region', { name: 'Your site is online' }).waitFor();
    // Nobody else can open localhost, and it says so.
    await editor.getByText('Your site is online, so far only on this computer.', { exact: true }).waitFor();
    const home = await visitor.goto(base);
    const main = visitor.locator('main');
    const broken = await main.locator('a[href^="/"]').evaluateAll(async (links) => {
      const each = links.map(async (a) => ((await fetch((a as HTMLAnchorElement).href)).ok ? [] : [(a as HTMLAnchorElement).href]));
      return (await Promise.all(each)).flat();
    });
    return { before, says, home: home!.status(), prices: /€/.test(await main.innerText()), broken };
  });
}
