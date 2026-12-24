// What people come for, done with a mouse and again with the keyboard alone, and how many actions each takes.
import type { Browser, FrameLocator, Locator, Page } from 'playwright-core';
import { call, withSite, type Site } from './parity.ts';
import { addHere, button, focused } from './screens.ts';
import { zipStore } from './zip.ts';

/** A click, an entry or a choice. Going from one place to the next with the keyboard is part of what follows it. */
interface Hands {
  press(target: Locator): Promise<void>;
  /** Opens a row of the list of posts, which the arrows go through. */
  open(title: string): Promise<void>;
  /** One entry, in the field that is given or in the one that has the focus. */
  write(text: string, field?: Locator): Promise<void>;
  /** The cursor goes into the first heading of the page. */
  into(canvas: FrameLocator): Promise<void>;
  /** One more of the block that has these words. The arrows go from block to block. */
  again(canvas: FrameLocator, words: string): Promise<void>;
  keyboard: boolean;
  count: number;
  /** Every key that was pressed, also on the way from one place to the next. Letters of a text do not count. */
  keys: number;
}

function mouse(page: Page): Hands {
  return {
    keyboard: false,
    count: 0,
    keys: 0,
    async press(target) {
      await target.click();
      this.count++;
    },
    open(title) {
      return this.press(page.locator('.grid-row').getByRole('link', { name: title, exact: true }));
    },
    into(canvas) {
      return this.press(canvas.locator('#page h1').first());
    },
    async again(canvas, words) {
      // It shows where the pointer is.
      await canvas.locator('#page').getByText(words).hover();
      return this.press(canvas.getByRole('button', { name: 'Add another price' }).first());
    },
    async write(text, field) {
      if (field) await field.fill(text);
      else await page.keyboard.type(text);
      this.count++;
    },
  };
}

function keyboard(page: Page): Hands {
  let keys = 0;
  const key = (name: string) => (keys++, page.keyboard.press(name));
  const reach = async (target: Locator) => {
    await target.waitFor();
    // As long as something moves in, the way there can still change.
    for (let step = 0; step < 200; step++) {
      if (await focused(target)) return;
      await key('Tab');
    }
    throw new Error(`the keyboard does not reach ${String(target)}`);
  };
  /** From block to block, until the one with these words is said. */
  const walk = async (canvas: FrameLocator, words: string) => {
    await reach(canvas.locator('#hands .keys'));
    for (let step = 0; step < 60; step++) {
      if ((await canvas.locator('#hands .said').innerText()).includes(words)) return;
      await key('ArrowDown');
    }
    throw new Error(`no block says ${words}`);
  };
  return {
    keyboard: true,
    count: 0,
    get keys() {
      return keys;
    },
    async press(target) {
      const kind = await target.evaluate((el) => (el instanceof HTMLInputElement ? el.type : ''));
      if (kind === 'radio') {
        // One radio button of a group can be reached. The arrows choose.
        const group = page.locator(`input[type=radio][name="${await target.getAttribute('name')}"]:checked`);
        await reach(group);
        for (let step = 0; step < 12 && !(await target.isChecked()); step++) await key('ArrowDown');
      } else {
        // One key leads from the page to the button that puts it online.
        if ((await target.getAttribute('aria-keyshortcuts')) && !(await focused(target))) {
          await key('ControlOrMeta+Enter');
          // The focus comes out of the canvas a few milliseconds later. If it does not, the long way there counts.
          for (let wait = 0; wait < 20 && !(await focused(target)); wait++) await page.waitForTimeout(25);
        }
        await reach(target);
        await key(kind ? 'Space' : 'Enter');
      }
      this.count++;
    },
    async open(title) {
      const row = page.locator('.grid-row').filter({ hasText: title });
      await row.waitFor();
      await reach(page.locator('.grid[role=grid]'));
      for (let step = 0; step < 50 && !(await row.evaluate((el) => el.classList.contains('is-active'))); step++) await key('ArrowDown');
      await key('Enter');
      this.count++;
    },
    async into(canvas) {
      await walk(canvas, 'Heading');
      await key('Enter');
      this.count++;
    },
    async again(canvas, words) {
      await walk(canvas, words);
      await key('ControlOrMeta+d');
      this.count++;
    },
    async write(text, field) {
      if (field) {
        await reach(field);
        if (!(await field.evaluate((el) => el instanceof HTMLInputElement && el.type.startsWith('date')))) {
          await key('ControlOrMeta+a');
        }
      }
      await page.keyboard.type(text);
      this.count++;
    },
  };
}

type Collections = { collections: { id: string; slug: string }[] };
const collectionsOf = async (page: Page) => {
  const { sites } = await call<{ sites: { id: string }[] }>(page, 'GET', '/api/editor/sites');
  return { site: sites[0].id, ...(await call<Collections>(page, 'GET', `/api/editor/sites/${sites[0].id}/collections`)) };
};

/** A site that has been online for a while: every page and every example is published. */
async function online({ editor, pages }: Site) {
  for (const { id } of (await collectionsOf(editor)).collections) {
    const { items } = await call<{ items: { id: string }[] }>(editor, 'GET', `/api/editor/collections/${id}/items`);
    for (const item of items) await call(editor, 'POST', `/api/editor/items/${item.id}/publish`, {});
  }
  for (const page of pages) await call(editor, 'POST', `/api/editor/pages/${page.id}/publish`, {});
}

/** A picture of one colour in the media library. */
const picture = (page: Page, colour: string) =>
  page.evaluate(async (colour) => {
    const canvas = document.createElement('canvas');
    canvas.width = canvas.height = 300;
    const draw = canvas.getContext('2d')!;
    draw.fillStyle = colour;
    draw.fillRect(0, 0, 300, 300);
    const form = new FormData();
    form.append('file', await new Promise<Blob>((done) => canvas.toBlob((b) => done(b!), 'image/png')), `${colour}.png`);
    const csrf = /gesso_csrf=([^;]+)/.exec(document.cookie)?.[1] ?? '';
    const res = await fetch('/api/editor/media', { method: 'POST', headers: { 'x-csrf-token': csrf }, body: form });
    return ((await res.json()) as { id: string }).id;
  }, colour);

/** The menu, or on a phone the bar at the bottom. */
const MENU = (page: Page) => page.locator('.site-nav, .foot-bar').filter({ visible: true });
const live = (page: Page) => page.locator('.live-card').getByText(/^Published/).first().waitFor();

/** The page is on the canvas and can be written on. */
const isOpen = async (page: Page) => {
  await page.locator('.shell .quick-row').first().waitFor({ state: 'attached' });
  await page.frameLocator('.canvas-frame').locator('#hands').waitFor({ state: 'attached' });
};

/** E1: the example becomes a site with own details that visitors can open. */
async function goOnline({ base, editor, visitor }: Site, by: Hands) {
  await editor.goto(`${base}/editor/`);
  const start = editor.getByRole('region', { name: 'Put your site online' });
  await by.write('+49 221 555 0142', start.getByLabel('Phone'));
  await by.write('Monday to Friday, 8:00 to 17:00', start.getByLabel('Opening hours'));
  await by.write('7 Market Lane, Cologne', start.getByLabel('Address', { exact: true }));
  // The words and pictures are still those that the starter suggests for this trade, and the button says so.
  await by.press(start.getByRole('button', { name: 'Put the home page and Contact online with our suggested words', exact: true }));
  await editor.getByRole('heading', { name: 'Your site is online' }).waitFor();
  // Every page that a visitor can get to.
  const pages = new Map<string, string>([['/', '']]);
  const broken = [];
  for (const path of pages.keys()) {
    if ((await visitor.goto(base + path))!.status() !== 200) broken.push(path);
    pages.set(path, await visitor.locator('body').innerHTML());
    const links = await visitor.locator('a[href^="/"]').evaluateAll((all) => all.map((a) => (a as HTMLAnchorElement).pathname));
    for (const link of links) if (!pages.has(link)) pages.set(link, '');
  }
  const all = [...pages.values()].join('\n');
  return {
    pages: pages.size,
    broken,
    /** Nobody has written the prices yet. */
    prices: (await visitor.request.get(`${base}/prices`)).status(),
    missing: ['+49 221 555 0142', 'Monday to Friday, 8:00 to 17:00', '7 Market Lane, Cologne', 'tel:+492215550142', 'q=7+Market+Lane'].filter((text) => !all.includes(text)),
    madeUp: ['0555 0100', '05550100', '12 Garden Street', '12+Garden', 'Tuesday to Saturday', '€14'].filter((text) => all.includes(text)),
  };
}

/** E2: one word on a page that visitors see already. */
async function fixTypo(site: Site, by: Hands, there = false) {
  const { base, editor } = site;
  await online(site);
  if (there) {
    // The address in the browser is the entry.
    await editor.goto(`${base}/about/?edit`);
    by.count++;
    return correct(site, by);
  }
  await editor.goto(`${base}/editor/`);
  await editor.locator('.home h1').waitFor();
  await by.press(MENU(editor).getByRole('link', { name: 'Pages', exact: true }));
  await by.press(editor.locator('.page-card').filter({ hasText: '/about' }).getByRole('link').first());
  return correct(site, by);
}
async function correct({ base, editor, visitor }: Site, by: Hands) {
  await isOpen(editor);
  await by.into(editor.frameLocator('.canvas-frame'));
  await editor.keyboard.press('ControlOrMeta+a');
  await by.write('A new first line');
  await by.press(button(editor.locator('.topbar'), 'Publish'));
  await live(editor);
  await visitor.goto(`${base}/about/`);
  return visitor.locator('h1').innerText();
}

/** E3: a page of one's own, in the menu. */
async function addPage(site: Site, by: Hands) {
  const { base, editor, visitor } = site;
  await online(site);
  await editor.goto(`${base}/editor/`);
  await editor.locator('.home h1').waitFor();
  await by.press(button(editor.locator('.home'), 'New page'));
  const dialog = editor.getByRole('dialog', { name: 'New page' });
  await by.write('Opening hours', dialog.getByLabel('Page title'));
  await by.press(button(dialog, 'Create'));
  await isOpen(editor);
  const cursor = editor.frameLocator('.canvas-frame').locator('#page [contenteditable]:focus');
  const ready = await cursor.waitFor({ timeout: 2_000 }).then(() => true, () => false);
  if (ready) await by.write('Open every day');
  else {
    by.count++;
    await by.press((await addHere(editor)).getByRole('button', { name: /^Text/ }));
    // The cursor goes into the new text once its field has loaded.
    await editor.waitForFunction(() => document.activeElement?.matches('.quick textarea'));
    await by.write('Open every day', editor.locator('.quick textarea').first());
  }
  await by.press(button(editor.locator('.topbar'), 'Publish'));
  const panel = editor.getByRole('dialog', { name: 'Put this page online' });
  await by.press(panel.getByLabel('Show in the menu'));
  await by.press(button(panel, 'Publish'));
  await live(editor);
  await visitor.goto(`${base}/opening-hours/`);
  return {
    text: await visitor.locator('main').getByText('Open every day').count(),
    menu: await visitor.locator('header nav').getByRole('link', { name: 'Opening hours' }).count(),
  };
}

/** E4: a post that goes online by itself. */
async function planPost({ base, editor }: Site, by: Hands) {
  await editor.goto(`${base}/editor/`);
  await by.press(editor.locator('.home').getByRole('button', { name: 'New post' }).or(editor.locator('.home').getByRole('link', { name: 'New post' })));
  const title = editor.locator('.item-title textarea');
  await title.waitFor();
  await by.write('Summer weddings', title);
  await by.press(button(editor, 'More ways to publish'));
  await by.press(button(editor, 'Publish on a day you choose…'));
  const panel = editor.getByRole('dialog', { name: 'Put this post online' });
  const day = panel.locator('input[type="datetime-local"]');
  await day.waitFor();
  if (by.keyboard) {
    await by.write('06062099', day);
    await editor.keyboard.press('Tab');
    await editor.keyboard.type('0900AM');
  } else await by.write('2099-06-06T09:00', day);
  await by.press(panel.getByRole('button', { name: /^Schedule/ }));
  await editor.locator('.item-note').getByText('2099').waitFor();
  await editor.goto(`${base}/editor/`);
  return (await editor.getByRole('region', { name: 'Going live next' }).innerText()).replace(/\s+/g, ' ');
}

type Tree = { id: string; kind: string; props: { text?: string }; children: Tree[] };

/** E5: what visitors see comes back into the draft of a page, after a reload. */
async function goBack({ base, editor }: Site, by: Hands, id: string) {
  await call(editor, 'POST', `/api/editor/pages/${id}/publish`, {});
  const heading = (at: Tree): Tree | undefined => (at.kind === 'heading' ? at : at.children.map(heading).find(Boolean));
  const read = async () => heading((await call<{ root: Tree }>(editor, 'GET', `/api/editor/pages/${id}`)).root)!;
  const { site } = await collectionsOf(editor);
  const before = await read();
  await call(editor, 'POST', `/api/editor/sites/${site}/pages/${id}/changes`, {
    keep: true,
    patch: [{ op: 'set', id: before.id, prop: 'text', value: 'Not what I meant' }],
  });
  await editor.goto(`${base}/editor/?page=${id}`);
  await isOpen(editor);
  await by.press(button(editor.locator('.topbar'), 'Menu'));
  await by.press(button(editor.locator('.action-list'), 'Back to what is live'));
  await editor.locator('.edit-status').getByText('Live', { exact: true }).waitFor();
  return (await read()).props.text === before.props.text;
}
const starterBack = (site: Site, by: Hands) => goBack(site, by, site.pages.find((page) => page.slug === 'about')!.id);
async function ownBack(site: Site, by: Hands) {
  const { id } = await call<{ id: string }>(site.editor, 'POST', '/api/editor/pages', { title: 'Mine', slug: 'mine', layout: 'article' });
  return goBack(site, by, id);
}
async function importedBack(site: Site, by: Hands) {
  const zip = zipStore([{ name: 'old.html', data: Buffer.from('<!doctype html><title>Old</title><h1>From the old site</h1>') }]);
  const id = await site.editor.evaluate(async (zip) => {
    const form = new FormData();
    form.append('file', new File([Uint8Array.from(atob(zip), (char) => char.charCodeAt(0))], 'site.zip', { type: 'application/zip' }));
    const csrf = /gesso_csrf=([^;]+)/.exec(document.cookie)?.[1] ?? '';
    const res = await fetch('/api/editor/import', { method: 'POST', headers: { 'x-csrf-token': csrf }, body: form });
    return ((await res.json()) as { pages: { id: string }[] }).pages[0]!.id;
  }, zip.toString('base64'));
  return goBack(site, by, id);
}

/** E5 for a post: what was typed over it goes, and what visitors read is back. */
async function postBack(site: Site, by: Hands) {
  const { base, editor } = site;
  await online(site);
  const posts = (await collectionsOf(editor)).collections.find((c) => c.slug === 'posts')!.id;
  const { items } = await call<{ items: { id: string }[] }>(editor, 'GET', `/api/editor/collections/${posts}/items`);
  await editor.goto(`${base}/editor/?item=${items[0].id}`);
  const title = editor.locator('.item-title textarea');
  await title.waitFor();
  const stored = async () => (await call<{ data: { title: string } }>(editor, 'GET', `/api/editor/items/${items[0].id}`)).data.title;
  const before = await stored();
  await title.fill('Not what I meant');
  for (let tries = 0; (await stored()) === before; tries++) {
    if (tries > 50) throw new Error('the change was never saved');
    await editor.waitForTimeout(100);
  }
  await editor.reload();
  await title.waitFor();
  await by.press(button(editor, 'More for this post'));
  await by.press(button(editor, 'Back to what is live'));
  await editor.waitForFunction((was) => document.querySelector<HTMLTextAreaElement>('.item-title textarea')?.value === was, before);
  return (await stored()) === before;
}

/** E6: another picture for a post that visitors see. */
async function swapPicture(site: Site, by: Hands) {
  const { base, editor } = site;
  await online(site);
  const posts = (await collectionsOf(editor)).collections.find((c) => c.slug === 'posts')!.id;
  const [first, second] = [await picture(editor, 'orange'), await picture(editor, 'green')];
  const post = await call<{ id: string }>(editor, 'POST', `/api/editor/collections/${posts}/items`, { data: { title: 'Winter flowers', cover: first } });
  await call(editor, 'POST', `/api/editor/items/${post.id}/publish`, {});
  await editor.goto(`${base}/editor/`);
  await editor.locator('.home h1').waitFor();
  await by.press(MENU(editor).getByRole('link', { name: 'Posts', exact: true }));
  await by.open('Winter flowers');
  await by.press(editor.locator('[data-field="cover"]').getByRole('button', { name: /^(Replace|Change|Choose)/ }).first());
  const library = editor.getByRole('dialog', { name: 'Choose a picture' });
  await by.press(library.locator('.media-grid').getByRole('button', { name: 'green.png' }));
  await library.waitFor({ state: 'detached' });
  await by.press(button(editor.locator('.publish-split'), 'Publish'));
  await live(editor);
  const { data } = await call<{ data: { cover: string } }>(editor, 'GET', `/api/editor/items/${post.id}`);
  return data.cover === second;
}

/** E7: one more price, which looks like the one before it. */
async function addPrice({ base, editor, pages }: Site, by: Hands) {
  await editor.goto(`${base}/editor/?page=${pages.find((page) => page.slug === 'prices')!.id}`);
  const canvas = editor.frameLocator('.canvas-frame');
  const prices = canvas.locator('#page h2').filter({ hasNotText: 'Good to know' });
  const large = canvas.getByRole('heading', { name: 'Large bouquet' });
  await large.waitFor();
  await canvas.locator('#hands').waitFor({ state: 'attached' });
  await by.again(canvas, 'Large bouquet');
  await canvas.locator('#page [contenteditable]:focus').waitFor();
  await by.write('Wreath');
  const added = canvas.getByRole('heading', { name: 'Wreath' });
  await added.waitFor();
  const looks = (el: Locator) => el.evaluate((node) => {
    const style = getComputedStyle(node);
    return ['fontFamily', 'fontSize', 'fontWeight', 'color', 'margin', 'lineHeight', 'display'].map((key) => style[key as 'color']).join('|');
  });
  return { prices: await prices.count(), alike: (await looks(added)) === (await looks(large)) };
}

const JOBS = {
  online: ['local-business', goOnline],
  price: ['local-business', addPrice],
  typo: ['blog', fixTypo],
  typoThere: ['blog', (site: Site, by: Hands) => fixTypo(site, by, true)],
  page: ['blog', addPage],
  plan: ['blog', planPost],
  starterBack: ['blog', starterBack],
  ownBack: ['blog', ownBack],
  importedBack: ['blog', importedBack],
  postBack: ['blog', postBack],
  picture: ['blog', swapPicture],
} as const;
export type Job = keyof typeof JOBS;

/** One job on a site of its own: what came of it, and the actions it took. */
export async function work(browser: Browser, bin: string, job: Job, how: 'mouse' | 'keyboard', width = 1440): Promise<{ result: unknown; actions: number; keys: number }> {
  const [starter, go] = JOBS[job];
  return withSite(browser, bin, starter, async (site) => {
    await site.editor.setViewportSize({ width, height: width < 768 ? 844 : 900 });
    const by = how === 'mouse' ? mouse(site.editor) : keyboard(site.editor);
    return { result: await go(site, by), actions: by.count, keys: by.keys };
  });
}
