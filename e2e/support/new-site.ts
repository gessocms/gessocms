// The first minutes with Gesso, each step on the screen: an account, a site for one's trade, and its first page.
import type { Browser } from 'playwright-core';
import { withServer } from './parity.ts';
import { button, PASSWORD } from './screens.ts';

export function firstMinutes(browser: Browser, bin: string) {
  return withServer(bin, async (base) => {
    const context = await browser.newContext({ viewport: { width: 1440, height: 900 } });
    try {
      await context.route((to) => to.hostname !== 'localhost', (route) => route.abort());
      const page = await context.newPage();
      await page.goto(`${base}/editor/`);
      const rule = page.getByText('at least 15 characters');
      await page.getByLabel('Your name').fill('Sandra');
      await page.getByLabel('Email').fill('sandra@gesso.test');
      const rules = [await rule.count()];
      const type = async (password: string) => {
        await page.getByLabel('New password').fill(password);
        await page.getByLabel('Confirm password').fill(password);
        await button(page, 'Create account').click();
      };
      await type('short');
      await page.locator('[aria-invalid="true"]').first().waitFor();
      rules.push(await rule.count());
      await type(PASSWORD);
      const name = page.getByLabel('Site name');
      const saved = button(page, 'I\u2019ve saved my key');
      await name.or(saved).first().waitFor();
      if (await saved.isVisible()) await saved.click();

      await name.fill('Salon Sandra');
      const shop = page.locator('label.starter.local-business');
      await shop.click();
      const question = page.getByRole('group', { name: 'What does your business do?' });
      const [above, below] = [await shop.boundingBox(), await question.boundingBox()];
      // Its answers are in sight below the starter that asks for them.
      const near = Math.abs(below!.y - above!.y - above!.height) < 40;
      await question.getByText('Hair', { exact: false }).first().click();
      await button(page, 'Create site').click();
      await page.getByRole('heading', { name: 'Put your site online' }).waitFor();

      await page.locator('.site-nav').getByRole('link', { name: 'Pages', exact: true }).click();
      await page.locator('a[href^="?page="]').first().click();
      const out = page.locator('.action-list > .sign-out');
      await out.waitFor({ state: 'attached' });
      const color = (el: Element) => getComputedStyle(el).color;
      const plain = (await out.evaluate(color)) === (await page.locator('.action-list > .account-trigger').evaluate(color));
      return { rules, near, plain };
    } finally {
      await context.close();
    }
  });
}
