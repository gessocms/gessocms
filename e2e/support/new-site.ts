// The first minutes with Gesso, each step on the screen: an account, a site for one's trade, and its first page.
import type { Browser } from 'playwright-core';
import { call, withServer, withSite } from './parity.ts';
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
      // Nothing covers the button of a starter, whose preview has come by now.
      await shop.locator('iframe.ready').waitFor();
      const seen = await shop.locator('input').evaluate((input) => {
        const { x, y, width, height } = input.getBoundingClientRect();
        return document.elementFromPoint(x + width / 2, y + height / 2) === input;
      });
      // Neither the question nor what the keyboard reaches lies below the bar at the bottom.
      const free = (el: Element) => {
        const { x, y, width, height } = el.getBoundingClientRect();
        const top = document.elementFromPoint(x + width / 2, y + height / 2);
        return !!top && (el.contains(top) || top.contains(el));
      };
      await button(page, 'One question is still open.').click();
      const reached = [await question.evaluate(free)];
      for (let k = 0; k < 4; k++) {
        await page.keyboard.press('ArrowRight');
        reached.push(await page.evaluate(() => document.activeElement!.getAttribute('name') === 'kind') && await question.locator(':focus').evaluate(free));
      }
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
      return { rules, near, seen, reached, plain };
    } finally {
      await context.close();
    }
  });
}

type Start = { online: boolean; facts: { what: string; text: string }[]; own: { now: string }[] };

/** Three details of one's own, one of them emptied again, and at once the button. Then the number of the example, typed. */
export function emptiedDetail(browser: Browser, bin: string) {
  return withSite(browser, bin, 'local-business-hair', async ({ base, editor }) => {
    await editor.goto(`${base}/editor/`);
    await editor.getByRole('heading', { name: 'Put your site online' }).waitFor();
    const { sites } = await call<{ sites: { id: string }[] }>(editor, 'GET', '/api/editor/sites');
    const now = () => call<Start>(editor, 'GET', `/api/editor/sites/${sites[0].id}/start`);
    const go = editor.locator('.start-go button').first();
    const phone = editor.getByLabel('Phone', { exact: true });
    for (const [name, own] of [['Phone', '0201 118'], ['Opening hours', 'Every day'], ['Address', '3 Mill Lane']]) {
      await editor.getByLabel(name, { exact: true }).fill(own);
      await editor.keyboard.press('Tab');
    }
    await editor.locator('.start-label').getByText('Saved', { exact: true }).nth(2).waitFor();
    const ready = await go.innerText();
    const asks = [];
    for (const typed of ['', '0555 0100']) {
      await phone.fill(typed);
      await go.click();
      // Long enough for a request that must not be sent.
      await editor.waitForTimeout(1500);
      asks.push([await go.innerText(), await phone.evaluate((el) => el === document.activeElement), (await now()).online]);
    }
    return { ready: /^Put .+ online with our suggested words$/.test(ready), asks, own: (await now()).own.length };
  });
}
