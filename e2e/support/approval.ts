// Head office approves first: a change for many locations goes back once and comes again, and a post gets an end date.
import type { Browser, Page } from 'playwright-core';
import { openChain, reads } from './locations.ts';
import { call, withSite, type Site } from './parity.ts';
import { button, join } from './screens.ts';

/** From now on somebody else approves what visitors would see. */
async function asksForApproval({ editor }: Site): Promise<void> {
  const { sites } = await call<{ sites: { id: string }[] }>(editor, 'GET', '/api/editor/sites');
  await call(editor, 'PUT', `/api/editor/sites/${sites[0]!.id}/policy`, { requireApproval: true });
}

const keyKept = (page: Page) => button(page, 'I’ve saved my key').click();

/** The form that every change is sent with: to somebody, for a day, with a word about it. */
async function sendTo(page: Page, name: string, day: string, message: string): Promise<void> {
  const ask = page.getByRole('dialog', { name: 'Approval required' });
  await ask.getByLabel('Message for the reviewer').fill(message);
  await ask.getByText('Choose who looks at it, and by when').click();
  await ask.getByRole('checkbox', { name }).check();
  await ask.getByLabel('Needed by').fill(day);
  await button(ask, 'Send for review').click();
  await button(page.getByRole('dialog', { name: 'Sent for review' }), 'Done').click();
}

/** Somebody who only writes changes a price for every location. The owner looks at real pages, wants another price, and approves that. */
export function askHeadOffice(browser: Browser, bin: string): Promise<Record<string, unknown>> {
  return withSite(browser, bin, 'chain', async (site) => {
    const { base, editor: owner } = site;
    const errors: string[] = [];
    await openChain(site);
    await asksForApproval(site);
    const cora = await join(browser, site, 'contributor', 'Cora Contributor');
    for (const page of [owner, cora]) page.on('pageerror', (error) => errors.push(error.message));
    const path = '/locations/sand-gate/';
    try {
      await keyKept(cora);
      await cora.goto(`${base}/editor/?tab=Locations`);
      await button(cora, 'Change for many').click();
      const form = cora.getByRole('dialog', { name: 'Change for many' });
      await form.getByLabel('What changes?').selectOption('price');
      await form.getByLabel('Service').selectOption({ label: await form.getByRole('option', { name: /^Yearly check/ }).innerText() });
      await form.getByLabel('New price').fill('from €987');
      await button(form, 'See what changes').click();
      await cora.frameLocator('.shown-page').getByText('from €987').first().waitFor();
      const reach = await form.locator('.loc-look > strong').innerText();
      await button(form, 'Send for review').click();
      await sendTo(cora, 'Parity', '2099-05-07', 'As agreed with the shops');
      await form.waitFor({ state: 'detached' });

      // The owner reads and sees the same, and nothing is online yet.
      await owner.goto(`${base}/editor/`);
      await owner.locator('main').getByText('Change for locations:').first().click();
      const request = owner.getByRole('dialog', { name: /^Change for locations/ });
      await owner.frameLocator('.shown-page').getByText('from €987').first().waitFor();
      const same = (await request.locator('.loc-look > strong').innerText()) === reach;
      const early = await reads(site, path, 'from €987', false);
      await button(request, 'Ask for changes').click();
      const needsNote = await request.getByText('Write what should change.').isVisible();
      await request.getByLabel('Note').fill('€950, please');
      await button(request, 'Ask for changes').click();
      await request.getByText('Changes asked for', { exact: true }).waitFor();

      // It comes back with everything that was sent.
      await cora.goto(`${base}/editor/`);
      await cora.locator('main').getByText('Change for locations:').first().click();
      const back = cora.getByRole('dialog', { name: /^Change for locations/ });
      await back.getByText('€950, please').waitFor();
      await back.getByRole('link', { name: 'Correct it' }).click();
      const again = cora.getByRole('dialog', { name: 'Change for many' });
      const kept = await again.getByLabel('New price').inputValue();
      await again.getByLabel('New price').fill('from €950');
      await button(again, 'See what changes').click();
      await button(again, 'Send for review').click();
      await sendTo(cora, 'Parity', '2099-05-07', 'With €950');

      await owner.goto(`${base}/editor/`);
      await owner.locator('main').getByText('Change for locations:').first().click();
      await button(request, 'Approve and apply').click();
      await request.getByText('Approved', { exact: true }).waitFor();
      return { same, early, needsNote, kept, online: await reads(site, path, 'from €950'), first: await reads(site, path, 'from €987', false), errors };
    } finally {
      await cora.context().close();
    }
  });
}

/** The day a post goes offline: asked for by whoever only writes, and planned once somebody approved it. */
export function askForAnEnd(browser: Browser, bin: string): Promise<Record<string, unknown>> {
  return withSite(browser, bin, 'blog', async (site) => {
    const { base, editor: owner, pages } = site;
    for (const page of pages) await call(owner, 'POST', `/api/editor/pages/${page.id}/publish`);
    const { sites } = await call<{ sites: { id: string }[] }>(owner, 'GET', '/api/editor/sites');
    const { items } = await call<{ items: { id: string; title: string }[] }>(owner, 'GET', `/api/editor/sites/${sites[0]!.id}/items?collection=posts&limit=1`);
    const post = items[0]!;
    await call(owner, 'POST', `/api/editor/items/${post.id}/publish`);
    await asksForApproval(site);
    const planned = () => call<{ endAt: string; status: string } | null>(owner, 'GET', `/api/editor/items/${post.id}/end`);
    const cora = await join(browser, site, 'contributor', 'Cora Contributor');
    try {
      await keyKept(cora);
      await cora.goto(`${base}/editor/?item=${post.id}`);
      await cora.getByRole('button', { name: /^More for this/ }).click();
      await cora.getByRole('button', { name: 'End date and release' }).click();
      const later = cora.getByRole('dialog', { name: 'End date and release' });
      await later.locator('input[type=datetime-local]').fill('2099-05-31T18:00');
      await button(later, 'Take it offline then').click();
      await sendTo(cora, 'Parity', '2099-05-07', 'The offer is over then');
      const before = await planned();

      await owner.goto(`${base}/editor/`);
      await owner.locator('main').getByText(`Take "${post.title}" offline on a day`).first().click();
      const request = owner.getByRole('dialog', { name: `Take "${post.title}" offline on a day` });
      const day = await request.getByRole('cell', { name: /2099/ }).waitFor().then(() => true);
      await button(request, 'Approve and apply').click();
      await request.getByText('Approved', { exact: true }).waitFor();
      const after = await planned();
      return { before, day, after: after?.status, at: after?.endAt.slice(0, 7) };
    } finally {
      await cora.context().close();
    }
  });
}
