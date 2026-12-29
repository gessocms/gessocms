// What an owner switches on or takes along now and then: the look for a new version, and all content as a ZIP.
import { createServer } from 'node:http';
import type { AddressInfo } from 'node:net';
import { readFileSync } from 'node:fs';
import type { Browser } from 'playwright-core';
import { call, withServer } from './parity.ts';

const OWNER = { name: 'Olga', email: 'olga@gesso.test', password: 'e2e-owner-password' };
const feed = (entries: string) => `<?xml version="1.0" encoding="UTF-8"?>\n<feed xmlns="http://www.w3.org/2005/Atom"><title>Releases</title>${entries}</feed>`;
// Newer than any Gesso that runs this.
const RELEASE = '<entry><title>v99.0.0</title><link rel="alternate" href="https://github.com/gessocms/gessocms/releases/tag/v99.0.0"/><content type="html">&lt;h3&gt;Security&lt;/h3&gt;</content></entry>';

/** A stand-in answers where Gesso would ask for releases, so nobody outside hears of a test. */
export async function upkeep(browser: Browser, bin: string) {
  const asked: string[] = [];
  let answer = feed('');
  const releases = createServer((request, response) => {
    asked.push(`${request.method} ${request.headers['user-agent']}`);
    response.end(answer);
  });
  await new Promise<void>((done) => releases.listen(0, '127.0.0.1', done));
  const { port } = releases.address() as AddressInfo;
  try {
    return await withServer(bin, async (base) => {
      const context = await browser.newContext({ locale: 'en-GB' });
      await context.route((to) => to.hostname !== 'localhost', (route) => route.abort());
      const page = await context.newPage();
      const errors: string[] = [];
      page.on('pageerror', (error) => errors.push(String(error)));
      await page.goto(`${base}/editor/`);
      await call(page, 'POST', '/api/auth/setup', OWNER);
      await call(page, 'POST', '/api/editor/pages', { title: 'Rosa Flowers', slug: '', starter: 'local-business' });

      await page.goto(`${base}/editor/?tab=Backups`);
      const box = page.getByLabel('Look for a new version once a day');
      await box.waitFor();
      const before = { on: await box.isChecked(), asked: asked.length };
      await box.click();
      await page.getByText('There is no release of Gesso yet.').waitFor();
      await box.click();
      answer = feed(RELEASE);
      await box.and(page.locator(':enabled')).click();
      await page.getByText('Gesso 99.0.0 is out').first().waitFor();

      const card = page.getByRole('heading', { name: 'Take the content with you' });
      await card.scrollIntoViewIfNeeded();
      const coming = page.waitForEvent('download');
      await page.getByRole('link', { name: 'Download the content (ZIP)' }).click();
      const download = await coming;
      const zip = readFileSync(await download.path());

      await page.goto(`${base}/editor/`);
      await page.getByText('Gesso 99.0.0 is out').waitFor();
      await context.close();
      return { before, asked, errors, name: download.suggestedFilename(), zip };
    }, [], { GESSO_UPDATES_TEST_URL: `http://127.0.0.1:${port}/releases.atom` });
  } finally {
    releases.close();
  }
}
