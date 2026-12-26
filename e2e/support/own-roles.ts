// A role of the site's own, for one branch: made by an owner, given with an invitation, and used by the manager of that branch.
import type { Browser, Page } from 'playwright-core';
import { call, withSite } from './parity.ts';
import { button } from './screens.ts';
import { checkScreen } from './screen-check.ts';

type Shot = (page: Page, name: string) => Promise<unknown>;
const PASSWORD = 'a-long-enough-test-passphrase';

export function manageOneBranch(browser: Browser, bin: string, shot: Shot = async () => {}) {
  return withSite(browser, bin, 'local-business', async ({ base, editor, pages }) => {
    const wrong: string[] = [];
    const look = async (page: Page, name: string) => {
      wrong.push(...(await page.evaluate(checkScreen, { headings: true })).map((problem) => `${name}: ${problem}`));
      await shot(page, name);
    };
    // One page of the branch, which gets another below it, and one that is not theirs.
    const [own, other] = pages.filter((page) => page.slug).map(({ id, slug }) => ({ id, slug, name: slug[0].toUpperCase() + slug.slice(1) }));
    await call(editor, 'POST', '/api/editor/pages', { title: 'Porto', slug: `${own.slug}/porto` });


    // The role. What is for the whole site cannot be in one for a part of it.
    await editor.goto(`${base}/editor/?tab=Team`);
    await button(editor, 'Roles of your own').click();
    await editor.locator('legend:focus', { hasText: 'Roles of your own' }).waitFor();
    await button(editor, 'New role').click();
    const made = editor.getByRole('dialog', { name: 'New role' });
    await made.getByLabel('Name of the role').fill('Branch manager');
    await made.getByLabel(/^Publish ?Change what visitors see/).check();
    await made.getByLabel(/^Change settings/).check();
    await made.getByLabel(/^In a part that you choose for each person/).check();
    const settings = await made.getByLabel(/^Change settings/).isDisabled() && !(await made.getByLabel(/^Change settings/).isChecked());
    await look(editor, 'role');
    await button(made, 'Save').click();
    await editor.getByText('Branch manager is saved.').waitFor();
    await look(editor, 'roles');

    // An invitation asks where they work.
    await editor.getByLabel('Invite role').selectOption({ label: 'Branch manager · A part of the site' });
    await button(editor, 'Create invite link').click();
    const where = editor.getByRole('dialog', { name: 'Where they work' });
    await where.getByRole('searchbox').fill(own.name);
    await button(where, `Add with every page below: ${own.name}`).click();
    await look(editor, 'places');
    await button(where, 'Save').click();
    const link = editor.locator('.invite-box input[readonly]');
    await link.waitFor();
    const address = await link.inputValue();
    await look(editor, 'invited');

    const context = await browser.newContext({ viewport: { width: 1440, height: 844 } });
    try {
      await context.route((to) => to.hostname !== 'localhost', (route) => route.abort());
      const manager = await context.newPage();
      await manager.goto(address);
      const promised = await manager.getByText('with the role Branch manager').first().textContent();
      await manager.getByLabel('Your name').fill('Bia Porto');
      await manager.getByLabel('Email').fill('bia@gesso.test');
      await manager.getByLabel('New password').fill(PASSWORD);
      await manager.getByLabel('Confirm password').fill(PASSWORD);
      await button(manager, 'Create account').click();
      await button(manager, 'I’ve saved my key').click();
      await manager.getByRole('heading', { name: /, Bia$/ }).waitFor();
      await manager.getByRole('heading', { name: /^Join/ }).waitFor({ state: 'detached' });
      const menu = await manager.locator('.site-nav a').allTextContents();
      await look(manager, 'home');
      await manager.goto(`${base}/editor/?tab=Pages`);
      await manager.locator('.page-card, .cards li, .library-grid article').first().waitFor();
      const listed = (await call<{ pages: { slug: string }[] }>(manager, 'GET', '/api/editor/dashboard/pages')).pages.map(({ slug }) => slug).sort();
      await look(manager, 'pages');

      // Their own page can be written. The address of another one says why it does not open.
      await manager.goto(`${base}/editor/?page=${own.id}`);
      await manager.locator('.quick').waitFor();
      await look(manager, 'own page');
      const refused = await call(manager, 'GET', `/api/editor/pages/${other.id}`).then(() => 'open', (cause: Error) => cause.message.replace(/^.*?"message":"([^"]*)".*$/s, '$1'));
      await manager.goto(`${base}/editor/?page=${other.id}`);
      const said = await manager.getByRole('alert').textContent();
      await shot(manager, 'other page');

      // The key of the team: off until an owner shares it, and never shown again.
      await editor.goto(`${base}/editor/?tab=AI%20settings`);
      await editor.getByText('A key for the team').click();
      await button(editor, 'Set up a key for the team').click();
      const form = editor.locator('.team-key');
      await form.getByLabel('API key').fill('sk-not-a-real-key-0001');
      await form.getByLabel('Share this key').check();
      await form.getByLabel('Branch manager').check();
      await form.getByLabel('Questions a month for one person').fill('20');
      await look(editor, 'team key');
      await button(form, 'Save').click();
      await editor.getByText('The key of the team is saved.').waitFor();
      await look(editor, 'team key saved');
      const readBack = (await editor.content()).includes('sk-not-a-real-key') || JSON.stringify(await call(editor, 'GET', '/api/editor/ai/team')).includes('not-a-real');
      await manager.goto(`${base}/editor/?tab=AI%20settings`);
      const left = await manager.getByText('You have asked it 0 times this month, of 20.').textContent();
      await look(manager, 'uses team key');

      await editor.goto(`${base}/editor/?tab=Team`);
      const works = await editor.getByText('Works on: ').textContent();
      await look(editor, 'team');
      return { settings, promised, menu, listed, refused, said, readBack, left, works, wrong };
    } finally {
      await context.close();
    }
  });
}
