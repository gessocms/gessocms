// What an owner on their own computer is offered: the ways to visitors, and backups that need no setting.
import type { Browser } from 'playwright-core';
import { call, withServer } from './parity.ts';

const OWNER = { name: 'Olga', email: 'olga@gesso.test', password: 'e2e-owner-password' };

export function care(browser: Browser, bin: string) {
  return withServer(bin, async (base) => {
    const context = await browser.newContext({ locale: 'en-GB' });
    await context.route((to) => to.hostname !== 'localhost', (route) => route.abort());
    const page = await context.newPage();
    const errors: string[] = [];
    page.on('pageerror', (error) => errors.push(String(error)));
    await page.goto(`${base}/editor/`);
    await call(page, 'POST', '/api/auth/setup', OWNER);
    const { id } = await call<{ id: string }>(page, 'POST', '/api/editor/pages', { title: 'Home', slug: '', starter: 'blank' });
    await call(page, 'POST', `/api/editor/pages/${id}/publish`, {});

    await page.goto(`${base}/editor/`);
    const way = page.getByRole('button', { name: 'Put your site on the internet' });
    await way.focus();
    await page.keyboard.press('Enter');
    const dialog = page.getByRole('dialog', { name: 'Put your site on the internet' });
    await dialog.waitFor();
    const ways = await dialog.getByRole('heading', { level: 3 }).allInnerTexts();
    const said = await dialog.innerText();
    await page.keyboard.press('Escape');
    await dialog.waitFor({ state: 'detached' });
    const back = await way.evaluate((button) => button === document.activeElement);
    await way.click();
    await dialog.getByRole('link', { name: 'Choose a host' }).click();
    await page.locator('h2:focus').waitFor();
    const at = await page.locator('h2:focus').innerText();

    await page.goto(`${base}/editor/?tab=Backups`);
    const box = page.getByLabel('Make a backup in the night after a day with changes');
    await box.waitFor();
    const first = await box.isChecked();
    await box.click();
    await page.locator('label:has(input:not(:checked):enabled)', { hasText: 'Make a backup in the night' }).waitFor();
    await page.reload();
    await box.waitFor();
    const then = await box.isChecked();
    await context.close();
    return { ways, said, back, at, night: { first, then }, errors };
  });
}
