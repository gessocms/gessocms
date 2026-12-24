// A link that shows a draft to somebody without an account, from the menu in the editor to its end.
import type { Browser } from 'playwright-core';
import { call, withSite } from './parity.ts';
import { button } from './screens.ts';

export function sharePreview(browser: Browser, bin: string) {
  return withSite(browser, bin, 'blog', async ({ base, editor }) => {
    const { sites } = await call<{ sites: { id: string }[] }>(editor, 'GET', '/api/editor/sites');
    const { collections } = await call<{ collections: { id: string; slug: string }[] }>(editor, 'GET', `/api/editor/sites/${sites[0].id}/collections`);
    const posts = collections.find((c) => c.slug === 'posts')!.id;
    const post = await call<{ id: string }>(editor, 'POST', `/api/editor/collections/${posts}/items`, { data: { title: 'Not out yet', body: '<p>Only for Cleo</p>' } });

    await editor.goto(`${base}/editor/?item=${post.id}`);
    // Typed right before the link is made, so the link has to wait for it.
    await editor.getByRole('textbox', { name: 'Title', exact: true }).fill('Almost out');
    await button(editor, 'More for this post').focus();
    await editor.keyboard.press('Enter');
    await button(editor, 'Share a preview').focus();
    await editor.keyboard.press('Enter');
    const dialog = editor.getByRole('dialog', { name: 'Share a preview' });
    await dialog.getByLabel('Password').fill('for cleo only');
    await dialog.getByLabel('Guests can comment, with their name').check();
    await button(editor, 'Create link').click();
    const url = await dialog.getByLabel('Preview link').inputValue();

    const context = await browser.newContext({ viewport: { width: 390, height: 844 } });
    await context.route((to) => to.hostname !== 'localhost', (route) => route.abort());
    const guest = await context.newPage();
    try {
      await guest.goto(url);
      const asked = await guest.getByRole('heading', { level: 1 }).innerText();
      await guest.getByLabel('Password').fill('for cleo only');
      await button(guest, 'Open the preview').click();
      const draft = guest.frameLocator('#draft');
      const shown = await draft.getByRole('heading', { level: 1 }).innerText();
      const text = await draft.getByText('Only for Cleo').count();

      await guest.getByRole('button', { name: 'Comments' }).click();
      await guest.getByLabel('Your name').fill('Cleo');
      await guest.getByLabel('Your comment').fill('Ship it');
      await button(guest, 'Send').click();
      await guest.getByText('Comment sent.').waitFor();

      // The address of another page of the site leads nowhere from here.
      const elsewhere = await guest.request.get(url + '_page/about/');

      editor.once('dialog', (question) => question.accept());
      await dialog.getByRole('button', { name: 'Close dialog' }).click();
      await editor.goto(`${base}/editor/?item=${post.id}`);
      await editor.getByRole('button', { name: /^Comments/ }).click();
      const author = await editor.locator('.comment-preview strong').innerText();
      await button(editor, 'Close comments').click();

      await button(editor, 'More for this post').click();
      await button(editor, 'Share a preview').click();
      await dialog.getByRole('button', { name: /^Withdraw the link/ }).click();
      await dialog.getByRole('button', { name: 'Withdraw', exact: true }).click();
      await dialog.getByText('Link withdrawn.').waitFor();
      await guest.reload();
      const ended = await guest.getByRole('heading', { level: 1 }).innerText();
      return { asked, shown, text, elsewhere: elsewhere.status(), author, ended };
    } finally {
      await context.close();
    }
  });
}
