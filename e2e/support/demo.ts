// The public demo with a browser: one click, a price, and the page as its visitor sees it.
import type { Browser } from 'playwright-core';
import { canvasOf, saved } from './hands.ts';
import { withServer } from './parity.ts';
import { button } from './screens.ts';

/** What one visitor finds at one width, and what somebody else finds at the same address. */
export function tryTheDemo(browser: Browser, bin: string, width: number, height: number) {
  return withServer(bin, async (base) => {
    const mine = await browser.newContext({ viewport: { width, height } });
    const theirs = await browser.newContext();
    try {
      const page = await mine.newPage();
      const errors: string[] = [];
      page.on('pageerror', (error) => errors.push(error.message));
      page.on('response', (answer) => {
        // The demo keeps no connection open and says so.
        if (answer.status() >= 400 && !/\/stream\?/.test(answer.url())) errors.push(`${answer.status()} ${answer.url()}`);
      });
      const outside: string[] = [];
      page.on('request', (request) => {
        if (new URL(request.url()).hostname !== 'localhost') outside.push(request.url());
      });

      // The link of the website. Nothing has to be pressed there.
      await page.goto(`${base}/demo`);
      await page.waitForURL(/\/editor\/\?page=/);
      const bar = page.locator('.demo-bar');
      await bar.waitFor();
      const hint = bar.getByText('Click a price and change it.');
      await hint.waitFor();
      const price = canvasOf(page).getByText('€18', { exact: true });
      await price.waitFor();
      /** Whether nothing lies above the button of the bar. */
      const free = () => bar.getByRole('link', { name: 'Install Gesso' }).evaluate((el) => {
        const at = el.getBoundingClientRect();
        return el.contains(document.elementFromPoint(at.x + at.width / 2, at.y + at.height / 2));
      });
      const install = await free();

      await price.click();
      await page.keyboard.press('ControlOrMeta+a');
      await page.keyboard.type('€77');
      await page.keyboard.press('Escape');
      await saved(page);
      await canvasOf(page).getByText('€77', { exact: true }).waitFor();
      await hint.waitFor({ state: 'detached' });
      const ends = /deleted at \d/.test(await bar.innerText());

      await button(page, 'Publish').first().click();
      const site = await mine.newPage();
      for (let tries = 0; tries < 50; tries++) {
        await site.goto(`${base}/prices/`);
        if (await site.getByText('€77', { exact: true }).count()) break;
        await site.waitForTimeout(200);
      }
      const published = await site.getByText('€77', { exact: true }).count();

      const stranger = await theirs.newPage();
      await stranger.goto(`${base}/prices/`);
      const seen = await stranger.getByText('€77').count();
      return {
        ends,
        install,
        published,
        seen,
        sent: stranger.url().replace(base, ''),
        outside,
        errors,
      };
    } finally {
      await mine.close();
      await theirs.close();
    }
  }, ['--demo']);
}
