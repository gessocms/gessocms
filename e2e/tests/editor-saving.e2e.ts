// Needs the editor embedded in the server: run `npm run build` in editor/ first.
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { ensureWorkspace, openScreen } from '../support/workspace.ts';

type Live = ReturnType<NonNullable<ReturnType<typeof surfaceOf>>['page']>;

function livePage(): Live {
  const live = surfaceOf(engine);
  if (!live) throw new Error('no live browser surface');
  return live.page();
}

const canvas = (page: Live) => page.frameLocator('iframe[title="Page canvas"]');
const status = (page: Live, text: string) => page.locator('.save-state').getByText(text, { exact: true }).waitFor();
const heading = (page: Live, text: string) =>
  canvas(page).getByRole('heading', { name: text, exact: true }).waitFor();

/** Neither the open connection nor the regular check tells this tab what others do. From before it loads: a connection that is open cannot be blocked. */
const deaf = (page: Live) => page.route(/\/presence|\/api\/editor\/stream/, (route) => route.abort());

async function newPage(page: Live, title: string, slug: string) {
  await page.getByRole('button', { name: 'New page', exact: true }).click();
  await page.getByLabel('Page title').fill(title);
  await page.getByLabel('Page address').fill(slug);
  await page.getByRole('button', { name: 'Create', exact: true }).click();
  await heading(page, title);
}

/** On the first word, where a person double-clicks. Whoever has a key for the AI has one tool more beside the words. */
const ON_THE_WORDS = { position: { x: 24, y: 24 } };

/** Replace the heading, and leave the cursor in it. Escape leaves the text. */
async function type(page: Live, from: string, to: string) {
  await canvas(page).getByRole('heading', { name: from, exact: true }).dblclick(ON_THE_WORDS);
  await page.keyboard.press('ControlOrMeta+a');
  await page.keyboard.type(to, { delay: 20 });
}

test('typing on the canvas is saved without Enter, kept offline, and undone in one step', async ({ app, screen, browser }) => {
  await ensureWorkspace(app, screen, 'Saving Tester');
  const page = livePage();
  await browser.onDialog('accept');
  await newPage(page, 'Autosave', 'autosave-qa');
  let sent = 0;
  page.on('request', (r) => {
    if (r.method() === 'POST' && r.url().endsWith('/changes')) sent += 1;
  });

  const saved = page.waitForResponse((r) => r.url().endsWith('/changes') && r.ok());
  await type(page, 'Autosave', 'Salt & pepper');
  await saved;
  await status(page, 'Saved');
  expect(sent).toBe(1);
  await page.reload();
  await heading(page, 'Salt & pepper');

  await page.route('**/changes', (route) => route.abort());
  await type(page, 'Salt & pepper', 'Typed offline');
  await status(page, 'Offline, will retry');
  await page.reload();
  await heading(page, 'Typed offline');
  await page.unroute('**/changes');
  await status(page, 'Saved');
  await page.reload();
  await heading(page, 'Typed offline');

  await page.getByRole('button', { name: 'Undo', exact: true }).click();
  await heading(page, 'Salt & pepper');
  await page.getByRole('button', { name: 'Undo', exact: true }).click();
  await heading(page, 'Autosave');
});

test('two tabs combine their edits and ask when they clash', async ({ app, screen }) => {
  await ensureWorkspace(app, screen, 'Clash Tester');
  const one = livePage();
  await newPage(one, 'Shared', 'shared-qa');
  const two = await one.context().newPage();
  try {
    await two.goto(one.url());
    await heading(two, 'Shared');

    await type(one, 'Shared', 'From tab one');
    await one.keyboard.press('Escape');
    await heading(two, 'From tab one');

    // Tab two stops hearing about changes, then edits the same words.
    await two.route(/\/api\/editor\/pages\//, (route) => route.abort());
    await type(one, 'From tab one', 'One again');
    await one.keyboard.press('Escape');
    await status(one, 'Saved');
    await type(two, 'From tab one', 'Two as well');
    await two.keyboard.press('Escape');
    const ask = two.getByRole('alert', { name: 'Edits not saved' });
    await ask.getByText('One again', { exact: true }).waitFor();
    await ask.getByText('Two as well', { exact: true }).waitFor();
    await heading(one, 'One again');

    await two.unroute(/\/api\/editor\/pages\//);
    await ask.getByRole('button', { name: 'Keep mine' }).click();
    await status(two, 'Saved');
    await heading(one, 'Two as well');
  } finally {
    await two.close();
  }
});

test('text typed just before the tab goes away is kept', async ({ app, screen, browser }) => {
  await ensureWorkspace(app, screen, 'Leaving Tester');
  const page = livePage();
  await browser.onDialog('accept');
  await newPage(page, 'Leaving', 'leaving-qa');
  const { href } = new URL(page.url());

  // Steady typing, and gone with the last key.
  await type(page, 'Leaving', 'Typed and then reloaded at once');
  await page.reload();
  await heading(page, 'Typed and then reloaded at once');
  await status(page, 'Saved');

  // A tab that is killed gets no chance to say or send anything.
  await page.route('**/changes', (route) => route.abort());
  await type(page, 'Typed and then reloaded at once', 'Typed in a tab that was killed');
  const next = await page.context().newPage();
  try {
    await page.close();
    await next.goto(href);
    await heading(next, 'Typed in a tab that was killed');
    await status(next, 'Saved');
  } finally {
    await next.close();
  }
});

test('a click on Use theirs shows their text at once, and what follows is typed on it', async ({ app, screen }) => {
  await ensureWorkspace(app, screen, 'Theirs Tester');
  const one = livePage();
  await newPage(one, 'Theirs', 'theirs-qa');
  const two = await one.context().newPage();
  try {
    // Only the answer itself can bring the other text.
    await deaf(two);
    await two.goto(one.url());
    await heading(two, 'Theirs');
    await type(one, 'Theirs', 'Their words');
    await one.keyboard.press('Escape');
    await status(one, 'Saved');
    await type(two, 'Theirs', 'My words');
    await two.getByRole('alert', { name: 'Edits not saved' }).getByText('Heading text', { exact: true }).waitFor();
    await two.getByRole('button', { name: 'Use theirs' }).click();
    await canvas(two).getByRole('heading', { name: 'Their words', exact: true }).waitFor({ timeout: 1500 });

    await canvas(two).getByRole('heading', { name: 'Their words', exact: true }).dblclick(ON_THE_WORDS);
    await two.keyboard.press('End');
    await two.keyboard.type(' and mine', { delay: 20 });
    await heading(one, 'Their words and mine');
  } finally {
    await two.close();
  }
});

test('Keep mine overwrites only what the question was about', async ({ app, screen }) => {
  await ensureWorkspace(app, screen, 'Mine Tester');
  const one = livePage();
  await newPage(one, 'Mine', 'mine-qa');
  await one.getByRole('button', { name: 'Build', exact: true }).click();
  await one.getByLabel('Add block').selectOption('text');
  await canvas(one).getByText('Paragraph', { exact: true }).waitFor();
  await status(one, 'Saved');
  const two = await one.context().newPage();
  const say = async (page: Live, from: string, to: string) => {
    await canvas(page).getByText(from, { exact: true }).dblclick();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type(to, { delay: 20 });
  };
  try {
    await deaf(two);
    await two.goto(one.url());
    await heading(two, 'Mine');
    await say(one, 'Mine', 'Their heading');
    await say(one, 'Paragraph', 'Their paragraph');
    await one.keyboard.press('Escape');
    await status(one, 'Saved');

    const ask = two.getByRole('alert', { name: 'Edits not saved' });
    await say(two, 'Mine', 'My heading');
    await ask.getByText('Heading text', { exact: true }).waitFor();
    await say(two, 'Paragraph', 'My paragraph');
    await ask.getByRole('button', { name: 'Keep mine' }).click();
    // They changed the paragraph too, which the first question did not say.
    await ask.getByText('Paragraph text', { exact: true }).waitFor();
    await ask.getByText('Their paragraph', { exact: true }).waitFor();
    await ask.getByRole('button', { name: 'Use theirs' }).click();
    for (const page of [one, two]) {
      await heading(page, 'My heading');
      await canvas(page).getByText('Their paragraph', { exact: true }).waitFor();
    }
  } finally {
    await two.close();
  }
});

test('an unsent edit waits for the person who made it', async ({ app, screen, browser }) => {
  await ensureWorkspace(app, screen, 'Account Tester');
  const owner = livePage();
  await newPage(owner, 'Whose', 'whose-qa');
  const url = owner.url();
  await owner.getByRole('button', { name: 'Back to Home', exact: true }).click();
  await openScreen('Team', owner);
  await owner.getByLabel('Invite role').selectOption('editor');
  await owner.getByRole('button', { name: 'Create invite link', exact: true }).click();
  const second = owner.context().browser();
  if (!second) throw new Error('no browser for the second account');
  const context = await second.newContext();
  try {
    const page = await context.newPage();
    await page.goto(await owner.getByLabel('Invitation link').inputValue());
    await page.getByLabel('Your name').fill('Second Editor');
    await page.getByLabel('Email').fill('second-editor@gesso.test');
    await page.getByLabel('New password').fill('e2e-second-pass1');
    await page.getByLabel('Confirm password').fill('e2e-second-pass1');
    await page.getByRole('button', { name: 'Create account' }).click();
    await page.getByRole('button', { name: 'I’ve saved my key' }).click();
    await page.locator('.site-nav').waitFor();
    await page.goto(url);
    await heading(page, 'Whose');

    // The connection drops, and the owner signs in in the same browser before it is back.
    await page.route('**/changes', (route) => route.abort());
    await page.route(/\/presence/, (route) => route.abort());
    await type(page, 'Whose', 'Written by the second editor');
    await status(page, 'Offline, will retry');
    const mine = await context.cookies();
    await context.clearCookies();
    await context.addCookies(await owner.context().cookies());
    await page.unroute('**/changes');
    await page.getByRole('heading', { name: /Another account is signed in/ }).waitFor();
    // The invitation link is on screen once, so leaving it uncopied asks first.
    const answer = await browser.onDialog('accept');
    await owner.goto(url);
    await answer();
    await heading(owner, 'Whose');

    await context.clearCookies();
    await context.addCookies(mine);
    await page.unroute(/\/presence/);
    await status(page, 'Saved');
    await heading(owner, 'Written by the second editor');
    await owner.locator('.people[aria-label="Also here: Second Editor"]').waitFor();
  } finally {
    await context.close();
  }
});
