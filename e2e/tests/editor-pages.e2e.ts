// Needs the editor embedded in the server: run `npm run build` in editor/ first
// (CI does), then `npx e2e run --config e2e.config.ts` from here.
import { test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { ensureOwner } from '../support/owner.ts';

async function createPage(
  screen: {
    getByLabel: (name: string) => { fill: (value: string) => Promise<unknown> };
    getByRole: (role: string, name: string) => { tap: () => Promise<unknown> };
  },
  browser: { locator: (sel: string) => { click: () => Promise<unknown> } },
  title: string,
  slug: string,
) {
  await browser.locator('button[aria-label="New page"]').click();
  const dialog = screen.getByRole('dialog', 'New page');
  await expect(dialog).toBeVisible();
  await screen.getByLabel('Page title').fill(title);
  await screen.getByLabel('Page slug').fill(slug);
  await screen.getByRole('button', 'Create').tap();
  await expect(dialog).toBeHidden();
}

test('switch pages from Content, keep the page across reload and back', async ({ app, screen, browser }) => {
  await ensureOwner(app, screen, 'Pages Tester');

  await createPage(screen, browser, 'Switch One', 'switch-one');
  await expect(screen.getByRole('treeitem', 'heading · Switch One')).toBeVisible();
  await createPage(screen, browser, 'Switch Two', 'switch-two');
  await expect(screen.getByRole('treeitem', 'heading · Switch Two')).toBeVisible();
  await expect
    .poll(() => browser.evaluate(() => location.search.includes('page=')))
    .toBe(true);

  await browser.reload();
  await expect(screen.getByRole('treeitem', 'heading · Switch Two')).toBeVisible();

  await screen.getByRole('tab', 'Content').tap();
  await screen.getByRole('button', 'Switch One').tap();
  await expect(screen.getByRole('treeitem', 'heading · Switch One')).toBeVisible();

  await browser.reload();
  await expect(screen.getByRole('treeitem', 'heading · Switch One')).toBeVisible();
  await expect(browser.frameLocator('iframe[title="Page canvas"]').getByRole('heading', 'Switch One')).toBeVisible();

  await browser.evaluate(() => history.back());
  await expect(screen.getByRole('treeitem', 'heading · Switch Two')).toBeVisible();
});
