// Needs the editor embedded in the server: run `npm run build` in editor/ first
// (CI does), then `npx e2e run --config e2e.config.ts` from here.
import { test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { ensureWorkspace } from '../support/workspace.ts';

async function createPage(
  screen: {
    getByLabel: (name: string) => { fill: (value: string) => Promise<unknown> };
    getByRole: (role: string, name: string) => { tap: () => Promise<unknown> };
  },
  title: string,
  slug: string,
) {
  await screen.getByRole('button', 'New page').tap();
  const dialog = screen.getByRole('dialog', 'New page');
  await expect(dialog).toBeVisible();
  await screen.getByLabel('Page title').fill(title);
  await screen.getByLabel('Page address').fill(slug);
  await screen.getByRole('button', 'Create').tap();
  await expect(dialog).toBeHidden();
}

test('switch pages from Content, keep the page across reload and back', async ({ app, screen, browser }) => {
  await ensureWorkspace(app, screen, 'Pages Tester');

  await createPage(screen, 'Switch One', 'switch-one');
  await screen.getByRole('button', 'Build').tap();
  await expect(screen.getByRole('treeitem', 'heading · Switch One')).toBeVisible();
  await screen.getByRole('button', 'Menu').tap();
  await createPage(screen, 'Switch Two', 'switch-two');
  await expect(screen.getByRole('treeitem', 'heading · Switch Two')).toBeVisible();
  await expect
    .poll(() => browser.evaluate(() => location.search.includes('page=')))
    .toBe(true);

  await browser.reload();
  await expect(screen.getByRole('treeitem', 'heading · Switch Two')).toBeVisible();

  await screen.getByRole('tab', 'Pages').tap();
  await screen.getByRole('button', 'Switch One').tap();
  await expect(screen.getByRole('treeitem', 'heading · Switch One')).toBeVisible();

  await browser.reload();
  await expect(screen.getByRole('treeitem', 'heading · Switch One')).toBeVisible();
  await expect(browser.frameLocator('iframe[title="Page canvas"]').getByRole('heading', 'Switch One')).toBeVisible();

  await browser.evaluate(() => history.back());
  await expect(screen.getByRole('treeitem', 'heading · Switch Two')).toBeVisible();
});
