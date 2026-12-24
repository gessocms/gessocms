import { surfaceOf, test } from '@e2e-dev/web';
import { ensureWorkspace, openScreen } from '../support/workspace.ts';
import { engine } from '../support/engine.ts';

test('discuss a block with another editor and follow a notification back to its thread', async ({
  app,
  screen,
  browser: web,
}) => {
  await ensureWorkspace(app, screen, 'Discussion Owner');
  const live = surfaceOf(engine);
  if (!live) throw new Error('no live browser surface');
  const owner = live.page();
  const browser = live.context().browser();
  if (!browser) throw new Error('no browser for second editor');
  const context = await browser.newContext();
  try {
    const editor = await context.newPage();
    const click = (name: string) => owner.getByRole('button', { name, exact: true }).click();
    const teammate = (name: string) => editor.getByRole('button', { name, exact: true }).click();
    await click('New page');
    await owner.locator('.layout-options .article').click();
    await owner.getByLabel('Page title').fill('Launch brief');
    await owner.getByLabel('Page address').fill('collaboration-brief');
    await click('Create');
    await owner.locator('.quick').waitFor();
    const pageURL = owner.url();
    await openScreen('Team', owner);
    await owner.getByLabel('Invite role').selectOption('editor');
    await click('Create invite link');
    await editor.goto(await owner.getByLabel('Invitation link').inputValue());
    await editor.getByLabel('Your name').fill('Discussion Editor');
    await editor.getByLabel('Email').fill('editor@gesso.test');
    await editor.getByLabel('New password').fill('e2e-editor-pass1');
    await editor.getByLabel('Confirm password').fill('e2e-editor-pass1');
    await teammate('Create account');
    await editor.getByRole('button', { name: 'I’ve saved my key' }).click();
    await editor.locator('.site-nav').waitFor();
    // The invitation link is on screen once, so leaving it uncopied asks first.
    const answer = await web.onDialog('accept');
    await owner.goto(pageURL);
    await answer();
    await click('Build');
    await owner.getByRole('treeitem', { name: 'heading · Launch brief' }).click();
    await click('Menu');
    await click('Comments');
    await click('Comment on block');
    await owner.locator('.comment-compose textarea').fill('Check this headline before launch.');
    await click('Post comment');
    await owner.locator('.comment-message').getByText('Check this headline before launch.').waitFor();
    await click('Close comments');
    await click('Back to Home');

    // Whoever took no part yet finds the comments on the page.
    await editor.goto(pageURL);
    await teammate('Menu');
    await teammate('Comments');
    await editor.getByText('Check this headline before launch.').click();
    await editor.locator('.comment-message').getByText('Check this headline before launch.').waitFor();
    await editor.locator('.comments-context button.comment-target').click();
    await editor.locator('.comment-compose textarea').fill('Checked the headline.');
    await teammate('Post reply');
    await editor.locator('.comment-message').getByText('Checked the headline.').waitFor();

    await owner.reload();
    await owner.locator('.home').getByText(/Discussion Editor answered a comment/).waitFor();
    await owner.locator('.bell').click();
    const notices = owner.locator('.bell-panel');
    await notices.getByText(/Discussion Editor answered a comment/).waitFor();
    await notices.getByRole('link', { name: 'Launch brief' }).first().click();
    await owner.locator('.comment-message').getByText('Checked the headline.').waitFor();
    await click('Resolve');
    await click('Reopen');
    await owner.getByRole('button', { name: 'Resolve', exact: true }).waitFor();
  } finally {
    await context.close();
  }
});
