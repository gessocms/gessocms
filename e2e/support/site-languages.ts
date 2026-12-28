// A site in more than one language: from the settings to a translated page that visitors read.
import type { Browser, Page } from 'playwright-core';
import { siteId } from './hands.ts';
import { call, compareOpen, publishAndVisit, withSite, type SITES } from './parity.ts';
import { checkScreen } from './screen-check.ts';
import { button } from './screens.ts';

const title = (page: Page, name: string) => page.getByRole('heading', { level: 1, name, exact: true }).waitFor();

/** The owner adds two languages, translates a page beside its original and publishes it. */
export function translateSite(browser: Browser, bin: string, shots = ''): Promise<Record<string, unknown>> {
  return withSite(browser, bin, 'journal', async (site) => {
    const { base, editor, visitor, pages } = site;
    const errors: string[] = [];
    editor.on('console', (message) => message.type() === 'error' && errors.push(message.text()));
    editor.on('pageerror', (error) => errors.push(error.message));
    const problems: string[] = [];
    /** The screen as it is now, on a phone, a tablet and a computer. */
    const look = async (name: string) => {
      for (const width of [390, 768, 1440]) {
        await editor.setViewportSize({ width, height: 900 });
        const found = await editor.evaluate(checkScreen, { headings: true });
        problems.push(...found.map((one) => `${name} at ${width}: ${one}`));
        if (shots) await editor.screenshot({ path: `${shots}/${name}-${width}.png`, fullPage: true });
      }
    };
    await editor.setViewportSize({ width: 1440, height: 900 });
    const home = pages.find((page) => !page.slug)!;
    await publishAndVisit(site, home);
    const steps: Record<string, unknown> = {};
    const views = editor.getByRole('navigation', { name: 'Pages', exact: true });

    // Nothing of it before there is a second language.
    await editor.goto(`${base}/editor/?tab=Pages`);
    await title(editor, 'Pages');
    steps.before = [await views.count(), await visitor.content().then((html) => /hreflang/.test(html))];

    const id = await siteId(editor);
    await call(editor, 'PATCH', `/api/editor/sites/${id}`, { publicUrl: 'https://example.org' });
    await editor.goto(`${base}/editor/?tab=Site%20settings`);
    for (const lang of ['pt', 'ar']) {
      await editor.getByLabel('Add a language').selectOption(lang);
      await button(editor, 'Add').click();
      await button(editor, `Remove ${lang === 'pt' ? 'Português' : 'العربية'}`).waitFor();
    }
    await look('settings');

    await editor.goto(`${base}/editor/?tab=Pages`);
    await views.getByRole('link', { name: 'Languages' }).click();
    await title(editor, 'Languages');
    const row = editor.getByRole('listitem').filter({ has: editor.getByRole('link', { name: 'Translate Home into Português' }) });
    await row.waitFor();
    steps.waits = await row.getByText('Not translated').count();
    await look('list');
    await row.getByRole('link', { name: 'Translate Home into Português' }).click();
    const fields = editor.locator('.lang-own');
    await fields.first().waitFor();
    await look('translate');
    // Every text at once, as somebody who is quick.
    const texts = await editor.locator('.lang-own textarea').all();
    for (const [at, text] of texts.entries()) await text.fill(at ? `Texto ${at}` : 'Início');
    await button(editor, 'Save as a draft').click();
    const open = editor.getByRole('link', { name: 'Open the translation' });
    await open.waitFor();
    await look('translated');
    const own = new URL((await open.getAttribute('href'))!, editor.url()).searchParams.get('page')!;
    await publishAndVisit(site, { id: own, slug: 'pt' });
    steps.lang = await visitor.evaluate(() => document.documentElement.lang);
    steps.words = await visitor.evaluate(() => document.body.innerText.includes('Texto 1'));
    steps.versions = await visitor.locator('head link[hreflang]').evaluateAll((all) => all.map((link) => link.getAttribute('hreflang')));
    await visitor.goto(`${base}/`);
    steps.scripts = await visitor.locator('script[src]').count();

    // The same list from the menu of the page itself.
    await editor.goto(`${base}/editor/?page=${own}`);
    await button(editor.locator('.topbar'), 'Menu').click();
    await button(editor, 'Languages').click();
    const versions = editor.getByRole('dialog', { name: 'Languages' });
    await versions.getByText('Original', { exact: true }).waitFor();
    steps.dialog = await versions.getByRole('listitem').count();
    await look('versions');

    const forms = `/api/editor/sites/${id}/forms`;
    await call(editor, 'POST', forms, { title: 'Contact', fields: [{ label: 'Name', kind: 'text', required: true }, { label: 'Topic', kind: 'select', required: false, options: ['Sales', 'Help'] }] });
    for (const part of ['menu', 'forms']) {
      await editor.goto(`${base}/editor/?tab=Languages&lang=ar&of=${part}`);
      await editor.locator('.lang-form').first().waitFor({ state: 'attached' });
      const closed = editor.locator('.lang-words > summary');
      if (await closed.count()) await closed.first().click();
      await look(part);
    }
    return { ...steps, problems, errors };
  });
}

/** The first translation brings links to it, and all others go online in one step, each with its own check. */
export function publishTranslations(browser: Browser, bin: string): Promise<Record<string, unknown>> {
  return withSite(browser, bin, 'north-studio', async (site) => {
    const { base, editor, visitor, pages } = site;
    const errors: string[] = [];
    editor.on('pageerror', (error) => errors.push(error.message));
    await editor.setViewportSize({ width: 1440, height: 900 });
    const id = await siteId(editor);
    await call(editor, 'PATCH', `/api/editor/sites/${id}`, { publicUrl: 'https://example.org', languages: ['pt'] });
    for (const page of pages) await publishAndVisit(site, page);
    const home = pages.find((page) => !page.slug)!;
    const own: Record<string, { id: string; slug: string }> = {};
    for (const page of pages) {
      const at = `/api/editor/pages/${page.id}/languages/pt`;
      const { texts } = await call<{ texts: { key: string }[] }>(editor, 'GET', at);
      const said = texts.map(({ key }, i) => [key, { text: i ? `Texto ${i}` : `Página ${page.slug || 'inicial'}` }]);
      own[page.id] = (await call<{ own: { id: string; slug: string } }>(editor, 'POST', at, { texts: Object.fromEntries(said) })).own;
    }
    const steps: Record<string, unknown> = {};
    /** The languages that the home page leads to. */
    const links = async () => {
      await visitor.goto(`${base}/`);
      return visitor.locator('header a[hreflang]').evaluateAll((all) => all.map((link) => link.getAttribute('hreflang')));
    };
    steps.before = await links();

    await editor.goto(`${base}/editor/?page=${own[home.id].id}`);
    await button(editor.locator('.topbar'), 'Publish').click();
    const review = editor.getByRole('dialog', { name: 'Put this page online' });
    steps.offered = await review.getByRole('checkbox', { name: 'Links to the other languages' }).isChecked();
    await button(review, 'Publish').click();
    await editor.locator('.live-card').getByText(/^Published/).first().waitFor();
    steps.after = await links();

    await editor.goto(`${base}/editor/?tab=Languages&lang=pt`);
    await button(editor, 'Publish all translated pages').click();
    const all = editor.getByRole('dialog', { name: 'Publish these pages?' });
    await all.getByRole('group', { name: 'Pages' }).waitFor();
    steps.again = await all.getByRole('checkbox', { name: 'Links to the other languages' }).count();
    for (const one of await all.getByRole('checkbox').all()) await one.check();
    await all.getByRole('button', { name: /^Publish \d+$/ }).click();
    const done = editor.getByRole('dialog', { name: 'Done' });
    steps.went = await done.getByRole('status').innerText();
    await button(done, 'Close').first().click();
    await done.waitFor({ state: 'detached' });
    // Nothing is left to publish.
    await button(editor, 'Publish all translated pages').waitFor({ state: 'detached' });
    steps.live = [];
    for (const page of pages) (steps.live as unknown[]).push((await visitor.goto(`${base}/pt/${page.slug && `${own[page.id].slug}/`}`))?.status());

    // Several pages of the list, whatever their language.
    await editor.goto(`${base}/editor/?tab=Pages`);
    await button(editor, 'Choose several').click();
    const bar = editor.getByRole('region', { name: 'Chosen pages' });
    const boxes = editor.locator('.card-pick input');
    for (const at of [0, 1]) await boxes.nth(at).check();
    steps.chosen = await bar.getByRole('status').innerText();
    await button(bar, 'Publish').click();
    const none = editor.getByRole('dialog', { name: 'Publish these pages?' });
    await none.getByText('Visitors already see these pages as they are.').waitFor();
    await editor.keyboard.press('Escape');
    await none.waitFor({ state: 'detached' });
    await button(bar, 'Stop choosing').click();
    steps.stopped = await boxes.count();
    return { ...steps, pages: pages.length, errors };
  });
}

/** Every page of a site read from right to left: what the canvas draws, beside what visitors get. */
export function compareMirrored(browser: Browser, bin: string, name: (typeof SITES)[number]) {
  return withSite(browser, bin, name, async (site) => {
    const { base, editor, pages } = site;
    const at = `/api/editor/sites/${await siteId(editor)}`;
    await call(editor, 'PATCH', at, { languages: ['ar'] });
    const { appearance: _, ...look } = await call<{ appearance?: unknown; header: object | null }>(editor, 'GET', `${at}/appearance`);
    if (look.header) await call(editor, 'PUT', `${at}/appearance`, { ...look, header: { ...look.header, languages: true } });
    // A list shows what is in the language of its page, and the canvas samples while there is nothing.
    const { collections } = await call<{ collections: { id: string }[] }>(editor, 'GET', `${at}/collections`);
    for (const { id } of collections) {
      const { rows } = await call<{ rows: { id: string }[] }>(editor, 'GET', `${at}/languages/ar?of=${id}`);
      for (const row of rows) {
        const { own } = await call<{ own: { id: string } }>(editor, 'POST', `/api/editor/items/${row.id}/languages/ar`, { texts: {} });
        await call(editor, 'POST', `/api/editor/items/${own.id}/publish`);
      }
    }
    const mirrored: { id: string; slug: string }[] = [];
    for (const page of pages) {
      const { own } = await call<{ own: { id: string; slug: string } }>(editor, 'POST', `/api/editor/pages/${page.id}/languages/ar`, { texts: {} });
      const { drafts } = await call<{ drafts?: { id: string }[] }>(editor, 'GET', `/api/editor/pages/${own.id}/checks`);
      await call(editor, 'POST', `/api/editor/pages/${own.id}/publish`, { with: (drafts ?? []).map((draft) => draft.id) });
      mirrored.push({ id: own.id, slug: ['ar', own.slug].filter(Boolean).join('/') });
    }
    const found: Parameters<typeof compareOpen>[2] = { compared: 0, problems: [] };
    for (const page of mirrored) await publishAndVisit(site, page);
    for (const page of mirrored) {
      await publishAndVisit(site, page);
      if ((await site.visitor.evaluate(() => getComputedStyle(document.body).direction)) !== 'rtl') found.problems.push(`${page.slug} runs from the left`);
      // Its groups would stand in the order of the page: "1234567 30 49+".
      const turned = await site.visitor.locator('a[href^="tel:"]').evaluateAll((all) => all.filter((link) => {
        const text = document.createTreeWalker(link, NodeFilter.SHOW_TEXT).nextNode();
        const at = text?.textContent?.search(/\d/) ?? -1;
        const last = text?.textContent?.search(/\d\D*$/) ?? -1;
        if (!text || last <= at) return false;
        const place = (from: number) => { const range = document.createRange(); range.setStart(text, from); range.setEnd(text, from + 1); return range.getBoundingClientRect(); };
        const [first, end] = [place(at), place(last)];
        return first.top === end.top && first.left > end.left;
      }).map((link) => link.textContent));
      if (turned.length) found.problems.push(`${page.slug} turns ${turned.join()} around`);
      await editor.goto(`${base}/editor/?page=${page.id}#design`);
      await compareOpen(site, `/${page.slug}`, found);
    }
    return found;
  });
}
