import { surfaceOf, test } from '@e2e-dev/web';
import { ensureOwner } from '../support/owner.ts';
import { engine } from '../support/engine.ts';

test('discuss a block with another editor and follow a notification back to its thread', async ({
  app,
  screen,
  browser: web,
}) => {
  await ensureOwner(app, screen, 'Discussion Owner');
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
    await owner.getByLabel('Page slug').fill('collaboration-brief');
    await click('Create');
    await owner.getByRole('button', { name: 'Comments', exact: true }).waitFor();
    const pageURL = owner.url();
    await click('Dashboard');
    await click('Team');
    await owner.getByLabel('Invite role').selectOption('editor');
    await click('Create invite link');
    await editor.goto(await owner.getByLabel('Invitation link').inputValue());
    await editor.getByLabel('Your name').fill('Discussion Editor');
    await editor.getByLabel('Email').fill('editor@gesso.test');
    await editor.getByLabel('New password').fill('e2e-editor-pass1');
    await editor.getByLabel('Confirm password').fill('e2e-editor-pass1');
    await teammate('Create account');
    await editor.getByRole('button', { name: 'I’ve saved my key' }).click();
    await editor.getByRole('button', { name: 'Media', exact: true }).waitFor();
    // The invitation link is on screen once, so leaving it uncopied asks first.
    const answer = await web.onDialog('accept');
    await owner.goto(pageURL);
    await answer();
    await click('Build');
    await owner.getByRole('treeitem', { name: 'heading · Launch brief' }).click();
    await click('Comments');
    await click('Comment on block');
    await owner.locator('.comment-compose textarea').fill('Check this headline before launch.');
    await click('Post comment');
    await owner.locator('.comment-message').getByText('Check this headline before launch.').waitFor();
    await click('Close comments');
    await click('Dashboard');

    await editor.reload();
    await teammate('Inbox');
    await teammate('Approvals');
    await editor.getByRole('button', { name: 'Approvals', pressed: true }).waitFor();
    await teammate('Comments');
    await editor.locator('.inbox').getByRole('link', { name: 'Launch brief' }).click();
    await editor.locator('.comment-message').getByText('Check this headline before launch.').waitFor();
    await editor.locator('.comments-context button.comment-target').click();
    await editor.locator('.comment-compose textarea').fill('Checked the headline.');
    await teammate('Post reply');
    await editor.locator('.comment-message').getByText('Checked the headline.').waitFor();

    await owner.locator('.notification-bell').click();
    const notices = owner.locator('.notifications');
    await notices.getByText(/Discussion Editor replied/).waitFor();
    await notices.getByRole('button', { name: 'Mark all as read' }).click();
    await owner.locator('.notification-bell[aria-label="Notifications"]').waitFor({ state: 'attached' });
    await notices.getByRole('link', { name: 'Launch brief' }).click();
    await owner.locator('.comment-message').getByText('Checked the headline.').waitFor();
    await click('Resolve');
    await click('Reopen');
    await owner.getByRole('button', { name: 'Resolve', exact: true }).waitFor();
  } finally {
    await context.close();
  }
});
