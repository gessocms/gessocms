// What a team prepares together: a release that is reviewed, published and put back as one, the calendar, and texts that people suggest.
import type { Browser, Page } from 'playwright-core';
import { inspect } from './axe.ts';
import { cutOff } from './languages.ts';
import { call, withSite, type Site } from './parity.ts';
import { button, join } from './screens.ts';

type Item = { id: string };

/** A few things that visitors do not see yet, and the way to make more. */
export async function drafts({ editor }: Site) {
  const { sites } = await call<{ sites: { id: string }[] }>(editor, 'GET', '/api/editor/sites');
  const site = sites[0]!.id;
  const { collections } = await call<{ collections: { id: string; slug: string }[] }>(editor, 'GET', `/api/editor/sites/${site}/collections`);
  const posts = collections.find((one) => one.slug === 'posts')!.id;
  const write = (by: Page, title: string) => call<Item>(by, 'POST', `/api/editor/collections/${posts}/items`, { data: { title, body: '<p>Read this</p>' } });
  return { site, posts, write };
}

const comments = async (page: Page) => {
  await button(page, 'Menu').click();
  await button(page, 'Comments').click();
};

/** Somebody puts drafts into a release and asks one person. That person approves, publishes and puts back all of it. */
export function releaseTogether(browser: Browser, bin: string, look: (page: Page, name: string) => Promise<unknown> = async () => {}) {
  return withSite(browser, bin, 'blog', async (site) => {
    const { base, editor } = site;
    const { write } = await drafts(site);
    const writer = await join(browser, site, 'contributor', 'Cora Writer');
    try {
      await button(writer, 'I’ve saved my key').click();
      const made = [await write(writer, 'Spring prices'), await write(writer, 'Spring hours')];
      await writer.goto(`${base}/editor/?tab=Calendar`);
      await button(writer, 'New release').click();
      await writer.getByLabel('Name', { exact: true }).fill('Spring');
      await button(writer, 'Create').click();
      await writer.getByRole('heading', { name: 'Spring', exact: true }).waitFor();
      await look(writer, 'release-empty');
      await button(writer, 'Add drafts').click();
      const dialog = writer.getByRole('dialog', { name: 'Add drafts' });
      await dialog.getByLabel('Find a draft').fill('Spring');
      await dialog.getByLabel('Spring prices').check();
      await dialog.getByLabel('Spring hours').check();
      await look(writer, 'release-add');
      await button(dialog, 'Add').click();
      await dialog.waitFor({ state: 'detached' });
      await writer.getByText('Choose who looks at it, and by when').click();
      await writer.locator('.ask-who input[type=checkbox]').first().check();
      await writer.getByLabel('Needed by').fill('2099-05-04');
      await look(writer, 'release-ask');
      await button(writer, 'Send for review').click();
      await writer.getByText('It was sent for review.').waitFor();

      const live = async () => {
        const states = [];
        for (const { id } of made) {
          const { standing } = await call<{ standing: { public: boolean } }>(editor, 'GET', `/api/editor/items/${id}`);
          states.push(standing.public);
        }
        return states;
      };
      await editor.goto(`${base}/editor/`);
      const row = editor.locator('.rows--waiting li').filter({ hasText: 'Spring' });
      const told = await row.locator('p').first().innerText();
      const rows = await row.count();
      await look(editor, 'release-home');
      await row.getByRole('link', { name: 'Review: Spring' }).click();
      await button(editor, 'Approve').click();
      await editor.getByText('You approved everything in it.').waitFor();
      const before = await live();
      await button(editor, 'Publish now').click();
      await editor.getByText('All of it is online.').waitFor();
      await look(editor, 'release-online');
      const online = await live();
      await button(editor, 'Put back what was there before').click();
      await button(editor.getByRole('dialog'), 'Put it back').click();
      await editor.getByText('What was there before is back.').waitFor();
      return { rows, told: told.replace(/ · .* · /, ' · '), before, online, back: await live() };
    } finally {
      await writer.context().close();
    }
  });
}

/** Something that is planned gets another day: dragged there, and with the keyboard alone. It keeps its time. */
export function moveInCalendar(browser: Browser, bin: string, look: (page: Page, name: string) => Promise<unknown> = async () => {}) {
  return withSite(browser, bin, 'blog', async (site) => {
    const { base, editor } = site;
    const { write } = await drafts(site);
    const { id } = await write(editor, 'Summer hours');
    // The middle of next month, so that there is a day on both sides.
    const now = new Date();
    const next = (day: number) => new Date(Date.UTC(now.getUTCFullYear(), now.getUTCMonth() + 1, day, 9)).toISOString().slice(0, 19) + 'Z';
    const { revision } = await call<{ revision: string }>(editor, 'GET', `/api/editor/items/${id}/approval`);
    const { seen } = await call<{ seen: string }>(editor, 'GET', `/api/editor/items/${id}/checks`);
    await call(editor, 'POST', `/api/editor/items/${id}/schedule`, { revision, seen, publish_at: next(14) });
    const due = async () => (await call<{ publish_at: string }>(editor, 'GET', `/api/editor/items/${id}/schedule`)).publish_at.slice(8, 16);

    await editor.goto(`${base}/editor/?tab=Calendar`);
    await button(editor, 'Next month').click();
    const day = (of: number) => editor.locator('.publishing-cell').nth(of - 1);
    const chip = editor.locator('.publishing-cell small', { hasText: 'Summer hours' });
    await chip.waitFor();
    const days = [await due()];
    await chip.dragTo(day(20));
    await editor.locator('.publishing-news').getByText('goes online').waitFor();
    days.push(await due());
    await look(editor, 'calendar');

    // Only keys from here on.
    await button(editor, 'Move to another day: Summer hours').focus();
    await editor.keyboard.press('Enter');
    const field = editor.getByLabel(/^New day and time/);
    const focused = await field.evaluate((el) => el === document.activeElement);
    await field.fill(next(22).slice(0, 11) + '10:30');
    await look(editor, 'calendar-move');
    await editor.keyboard.press('Enter');
    await day(22).locator('small').waitFor();
    days.push(await due());
    await button(editor, 'Undo').focus();
    await editor.keyboard.press('Enter');
    await day(20).locator('small').waitFor();
    days.push(await due());
    return { days, focused };
  });
}

/** A release takes the day it proposes, its drafts say where they belong, and what is online gets an end from its menu. */
export function planTogether(browser: Browser, bin: string, look: (page: Page, name: string) => Promise<unknown> = async () => {}) {
  return withSite(browser, bin, 'blog', async (site) => {
    const { base, editor } = site;
    const { site: at, write } = await drafts(site);
    const { id } = await write(editor, 'Easter hours');
    const other = await write(editor, 'Easter bread');
    const online = await write(editor, 'Winter hours');
    await call(editor, 'POST', `/api/editor/items/${online.id}/publish`, {});

    await editor.goto(`${base}/editor/?tab=Calendar`);
    await button(editor, 'New release').click();
    // Without a click into the field: it has the focus.
    await editor.getByRole('dialog', { name: 'New release' }).waitFor();
    await editor.keyboard.type('Easter');
    await editor.keyboard.press('Enter');
    await editor.getByRole('heading', { name: 'Easter', exact: true }).waitFor();
    // The keyboard goes on in what has opened.
    const reads = await editor.evaluate(() => document.activeElement?.id);
    const { releases } = await call<{ releases: { id: string }[] }>(editor, 'GET', `/api/editor/sites/${at}/releases`);
    await call(editor, 'POST', `/api/editor/releases/${releases[0]!.id}/entries`, { drafts: [id, other.id] });
    await editor.reload();
    const day = await editor.locator('input[type="datetime-local"]').inputValue();
    await button(editor, 'Schedule').click();
    await editor.getByText('It is planned.').waitFor();
    const { publishAt } = await call<{ publishAt: string }>(editor, 'GET', `/api/editor/releases/${releases[0]!.id}`);

    await editor.goto(`${base}/editor/?item=${id}&review=1`);
    const panel = editor.locator('.publish-panel');
    await panel.getByText('This belongs to the release Easter').waitFor();
    const refused = await panel.getByRole('button', { name: /Schedule|off the schedule/ }).count();
    await look(editor, 'panel-in-release');
    await button(panel, 'Publish').click();
    const ask = editor.getByRole('dialog', { name: 'Publish it without the rest?' });
    await ask.waitFor();
    await look(editor, 'panel-alone');
    const box = (await ask.boundingBox())!, { width } = editor.viewportSize()!;
    const middle = Math.abs(box.x * 2 + box.width - width) < 40;
    const { standing } = await call<{ standing: { public: boolean } }>(editor, 'GET', `/api/editor/items/${id}`);
    await button(ask, 'Publish only this').click();
    await panel.waitFor({ state: 'detached' });
    const alone = await call<{ standing: { public: boolean } }>(editor, 'GET', `/api/editor/items/${id}`);
    const left = await call<{ entries: { targetId: string; settled: boolean }[] }>(editor, 'GET', `/api/editor/releases/${releases[0]!.id}`);

    await editor.goto(`${base}/editor/?item=${online.id}`);
    await editor.getByRole('button', { name: /^More/ }).or(editor.locator('header summary')).first().click();
    await editor.getByText('End date and release', { exact: true }).click();
    const later = editor.getByRole('dialog', { name: 'End date and release' });
    await later.getByLabel(/^Goes offline/).fill('2099-05-04T18:00');
    await look(editor, 'end-date-live');
    await button(later, 'Take it offline then').click();
    await button(later, 'Leave it online').waitFor();
    const end = await call<{ endAt: string } | null>(editor, 'GET', `/api/editor/items/${online.id}/end`);
    return {
      reads, asProposed: Date.parse(publishAt) > Date.now() && publishAt.slice(0, 16) === day, refused, middle, before: standing.public, alone: alone.standing.public,
      left: left.entries.map(({ targetId, settled }) => settled === (targetId === id)), end: end?.endAt.slice(0, 10),
    };
  });
}

/** A day on which something goes offline, chosen where it is published. */
export function endInPanel(browser: Browser, bin: string, look: (page: Page, name: string) => Promise<unknown> = async () => {}) {
  return withSite(browser, bin, 'blog', async (site) => {
    const { base, editor } = site;
    const { write } = await drafts(site);
    const { id } = await write(editor, 'Summer sale');
    await call(editor, 'POST', `/api/editor/items/${id}/publish`, {});
    await editor.goto(`${base}/editor/?item=${id}&review=1`);
    const panel = editor.locator('.publish-panel');
    await panel.getByText('End date and release').click();
    await panel.getByLabel(/^Goes offline/).fill('2099-05-04T18:00');
    await look(editor, 'end-date');
    await button(panel, 'Take it offline then').click();
    await panel.locator('.later [role=status]').filter({ hasText: '2099' }).waitFor();
    const chosen = await call<{ endAt: string; status: string }>(editor, 'GET', `/api/editor/items/${id}/end`);
    await button(panel, 'Leave it online').click();
    await button(panel, 'Take it offline then').waitFor();
    const after = await call<unknown>(editor, 'GET', `/api/editor/items/${id}/end`);
    // The same place puts it into a release.
    await panel.getByLabel('Name of the new release').fill('Autumn');
    await button(panel, 'Put it in').click();
    await panel.getByText('It goes online with a release.').or(panel.getByText('now. Visitors see nothing')).first().waitFor();
    await look(editor, 'end-release');
    return { chosen: [chosen.endAt, chosen.status], after };
  });
}

/** Somebody who may only comment types another text for a heading. Whoever edits reads of it at once, and keeps it. */
export function suggestText(browser: Browser, bin: string, look: (page: Page, name: string) => Promise<unknown> = async () => {}) {
  return withSite(browser, bin, 'blog', async (site) => {
    const { base, editor, pages } = site;
    const home = pages.find((page) => !page.slug)!;
    const heading = (of: Page) => of.frameLocator('.canvas-frame').getByRole('heading', { level: 1 });
    const reviewer = await join(browser, site, 'reviewer', 'Rita Reader');
    try {
      await button(reviewer, 'I’ve saved my key').click();
      await editor.goto(`${base}/editor/?page=${home.id}`);
      await heading(editor).waitFor();
      await comments(editor);

      await reviewer.goto(`${base}/editor/?page=${home.id}`);
      const was = await heading(reviewer).innerText();
      await heading(reviewer).click();
      await comments(reviewer);
      await button(reviewer, 'Comment on block').click();
      await button(reviewer, 'Suggest another text').click();
      const text = reviewer.getByLabel(/^Suggested text/);
      const offered = await text.inputValue();
      await text.fill('A better heading');
      await reviewer.getByLabel('Comment', { exact: true }).fill('Shorter, and it says more.');
      await look(reviewer, 'suggest');
      const sent = Date.now();
      await button(reviewer, 'Post comment').click();
      await reviewer.getByText('Another text is suggested here.').waitFor();

      // It comes to a screen that is open without anybody asking for it.
      await editor.locator('.comment-preview').filter({ hasText: 'Rita Reader' }).click();
      const soon = Date.now() - sent < 4000;
      await editor.locator('.comment-change').getByRole('link', { name: 'Review' }).click();
      const by = (await editor.locator('.review-by strong').first().innerText()).split(',')[0];
      await look(editor, 'suggest-review');
      await button(editor, 'Keep').click();
      await editor.getByText(/^You kept|^Kept|is kept|a draft/).first().waitFor();
      await reviewer.getByText('It was kept.').waitFor();
      await heading(reviewer).getByText('A better heading').waitFor();
      return { same: offered === was, soon, by };
    } finally {
      await reviewer.context().close();
    }
  });
}

/** A guest with a preview link points at a place. The team finds the block that it is about. */
export function pointAsGuest(browser: Browser, bin: string, look: (page: Page, name: string) => Promise<unknown> = async () => {}) {
  return withSite(browser, bin, 'blog', async (site) => {
    const { base, editor, pages } = site;
    const home = pages.find((page) => !page.slug)!;
    const { url } = await call<{ url: string }>(editor, 'POST', `/api/editor/pages/${home.id}/preview-links`, { comments: true, days: 7 });
    const context = await browser.newContext({ viewport: { width: 1200, height: 844 } });
    await context.route((to) => to.hostname !== 'localhost', (route) => route.abort());
    const guest = await context.newPage();
    try {
      await guest.goto(url.startsWith('http') ? url : base + url);
      const title = guest.frameLocator('#draft').getByRole('heading', { level: 1 });
      const words = await title.innerText();
      await guest.getByRole('button', { name: 'Comments' }).click();
      await button(guest, 'Point at a place').click();
      const box = (await title.boundingBox())!;
      await guest.mouse.move(box.x + 20, box.y + 10);
      await guest.locator('.mark').waitFor();
      await guest.mouse.click(box.x + 20, box.y + 10);
      await guest.getByLabel('Your name').fill('Cleo');
      await guest.getByLabel('Your comment').fill('Too loud');
      await look(guest, 'guest-comment');
      await button(guest, 'Send').click();
      await guest.getByText('Comment sent.').waitFor();
      await editor.goto(`${base}/editor/?page=${home.id}`);
      await comments(editor);
      await editor.locator('.comment-preview').first().click();
      const quote = await editor.locator('.comment-quote').innerText();
      await look(editor, 'guest-team');
      return { quoted: quote === words, block: await editor.locator('button.comment-target').count() };
    } finally {
      await context.close();
    }
  });
}

/** What is not readable, not named or cut off on a release, the calendar and the panel, in every language and width. */
export function readTogether(browser: Browser, bin: string): Promise<string[]> {
  return withSite(browser, bin, 'blog', async (site) => {
    const { base, editor } = site;
    const { site: id, write } = await drafts(site);
    const { id: online } = await write(editor, 'Winter hours');
    await call(editor, 'POST', `/api/editor/items/${online}/publish`, {});
    const soon = new Date(Date.now() + 3_600_000).toISOString().slice(0, 19) + 'Z';
    await call(editor, 'POST', `/api/editor/items/${online}/end`, { endAt: soon, known: null });
    const waits = await write(editor, 'Summer hours');
    const release = await call<{ id: string }>(editor, 'POST', `/api/editor/sites/${id}/releases`, { name: 'Summer' });
    const { entries } = await call<{ entries: { id: string; seen: string }[] }>(editor, 'POST', `/api/editor/releases/${release.id}/entries`, { drafts: [waits.id] });
    const seen = entries.map((one) => ({ id: one.id, seen: one.seen }));
    await call(editor, 'POST', `/api/editor/releases/${release.id}/review`, { action: 'submit', note: 'Please', seen, due_on: '2099-05-04' });

    const open: Record<string, [string, () => Promise<unknown>]> = {
      release: [`?release=${release.id}`, async () => {}],
      // In the last hour of a day the end is tomorrow, and in that of a month on the next page.
      calendar: ['?tab=Calendar', async () => {
        const [cell, move] = [editor.locator('.publishing-cell:has(.ending)'), editor.locator('.publishing-day li button').first()];
        if (soon.slice(0, 7) !== new Date().toISOString().slice(0, 7)) await editor.locator('.publishing-month-controls button').last().click();
        await cell.click();
        await move.click();
      }],
      panel: [`?item=${online}&review=1`, async () => {
        await editor.locator('.publish-panel .panel-more, .publish-panel .panel-older').last().locator('summary').click();
        await editor.locator('.later form').first().waitFor();
      }],
    };
    const found = new Set<string>();
    editor.on('pageerror', (error) => found.add(error.message));
    for (const language of ['en', 'pt-BR', 'es']) {
      await editor.context().addCookies([{ name: 'gesso_language', value: language, domain: 'localhost', path: '/editor' }]);
      for (const [name, [at, then]] of Object.entries(open))
        for (const width of [390, 768, 1440]) {
          await editor.setViewportSize({ width, height: 900 });
          await editor.goto(`${base}/editor/${at}`);
          await editor.locator('h1, .publish-panel h2').first().waitFor();
          await then();
          await editor.evaluate(() => document.fonts.ready.then(() => {}));
          const problems = [...(language === 'en' ? await inspect(editor, { headings: name !== 'panel' }) : []), ...(await editor.evaluate(cutOff))];
          // A cell of the month shows the start of a title. The day below has all of it.
          for (const problem of problems.filter((one) => !one.startsWith('small.'))) found.add(`${language}, ${name}, ${width} px: ${problem}`);
        }
    }
    return [...found];
  });
}
