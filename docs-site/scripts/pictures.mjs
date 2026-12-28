#!/usr/bin/env node
// Takes the pictures of these docs: the window, and for phones the part of it that matters. It starts a gesso of its own and carries out the steps of each
// page in it, with the names of buttons and menus that the page says. A step that no longer works stops
// it, so the pictures are also the test of the steps. It contacts nothing but this computer.
//
//   (cd editor && npm ci && npm run build) && cargo build -p gesso
//   (cd e2e && npm ci)
//   node docs-site/scripts/pictures.mjs [name ...]     all pictures, or those that are named
//
// GESSO=/path/to/gesso   another program than target/debug/gesso
// CHROMIUM=/path/to/one  another browser than the one of e2e/
// LOOKS=light            only one of the two looks, to try something
// OUT=/some/folder       puts the pictures elsewhere, to only try the steps
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';
import { all, blockAt, canvasOf, openEditor, saved, treeOf, wordsOf } from '../../e2e/support/hands.ts';
import { call, withServer } from '../../e2e/support/parity.ts';
import { payload, pdf, send } from '../../e2e/support/samples.ts';
import { addHere, button, join } from '../../e2e/support/screens.ts';
import { presser } from '../../website/scripts/press.mjs';

const at = (path) => fileURLToPath(new URL(`../../${path}`, import.meta.url));
const { chromium } = createRequire(at('e2e/package.json'))('playwright-core');
const OUT = process.env.OUT ? `${process.env.OUT}/` : at('docs-site/static/pictures/');
const BIN = process.env.GESSO ?? at('target/debug/gesso');
const LOOKS = process.env.LOOKS?.split(',') ?? ['light', 'dark'];
const SIZE = { width: 1160, height: 760 };
const OWNER = { name: 'Rosa', email: 'rosa@rosaflowers.example', password: 'e2e-owner-password' };
const only = process.argv.slice(2);
const wanted = (names) => !only.length || names.some((name) => only.includes(name));
const failed = [], done = new Set();

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
const press = await presser(browser);

async function keep(name, png) {
  const [{ bytes }] = await press(png, 0.8);
  mkdirSync(OUT, { recursive: true });
  writeFileSync(`${OUT}${name}.webp`, bytes);
}

/** On a phone the window would be too small to read. There the page shows this much of it, in CSS pixels. */
const PART = { width: 480, height: 460 };
/** The part that matters: what `near` names in the middle, or else from the edge of an open dialog, of what has the cursor, or of the heading. */
async function partOf(page, near) {
  const { width, height } = page.viewportSize();
  const last = async (list) => {
    for (const one of (await list.all()).reverse()) {
      const box = await one.boundingBox().catch(() => null);
      if (box && box.width > 40 && box.height > 8 && box.y < height && box.x < width) return box;
    }
  };
  const within = (from, room, size) => Math.round(Math.max(0, Math.min(from, room - size)));
  const put = (x, y) => ({ x: within(x, width, PART.width), y: within(y, height, PART.height), ...PART });
  if (near) {
    const box = await near(page).first().boundingBox();
    return put(box.width > PART.width - 40 ? box.x - 40 : box.x + box.width / 2 - PART.width / 2, box.y + box.height / 2 - PART.height / 2);
  }
  const open = await last(page.locator('dialog[open], [role=dialog], [role=menu], .action-list'));
  if (open) return put(open.width > PART.width ? open.x - 8 : open.x + open.width / 2 - PART.width / 2, open.y - 8);
  const box = await last(page.locator('main :is(input, textarea, select):focus')) ?? await last(page.locator('main h1, h1')) ?? { x: 0, y: 0 };
  return put(box.x - 16, box.y - 24);
}

/** A window that reaches only this computer. */
async function open(look, storageState, viewport = SIZE) {
  const context = await browser.newContext({ viewport, deviceScaleFactor: 1.3, colorScheme: look, storageState, reducedMotion: 'reduce', locale: 'en-GB', timezoneId: 'Europe/London' });
  await context.route((to) => to.hostname !== 'localhost', (route) => route.abort());
  const page = await context.newPage();
  page.setDefaultTimeout(8000);
  page.on('dialog', (dialog) => void dialog.accept());
  return page;
}

/** A gesso with an owner, and with a site when `starter` is given. `use` gets the way to take a picture. */
async function on(names, starter, use, more = []) {
  if (!wanted(names)) return;
  await withServer(BIN, async (base, dir) => {
    const editor = await open('light');
    await editor.goto(`${base}/editor/`);
    let state;
    if (starter !== undefined) {
      await call(editor, 'POST', '/api/auth/setup', OWNER);
      if (starter) await call(editor, 'POST', '/api/editor/pages', { title: starter === 'local-business' ? 'Rosa Flowers' : 'Rosa writes', slug: '', starter });
      state = await editor.context().storageState();
    }
    /** The steps of one page, in both looks. What they return is photographed, or else the window. */
    const shot = async (name, steps, options = {}) => {
      if (!wanted([name])) return;
      for (const look of LOOKS) {
        const page = await open(look, options.state ?? state, options.size);
        try {
          const what = (await steps(page, look)) ?? page;
          await page.waitForTimeout(500);
          await keep(`${name}-${look}`, await what.screenshot());
          // A finished website has a look for phones of its own.
          if (options.site) await page.setViewportSize({ width: 390, height: 440 });
          const clip = options.site ? undefined : await partOf(page, options.near), devtools = await page.context().newCDPSession(page);
          // Phones have two or three dots where this window has one.
          await devtools.send('Emulation.setDeviceMetricsOverride', { ...page.viewportSize(), deviceScaleFactor: 2, mobile: false });
          await keep(`${name}-phone-${look}`, await page.screenshot({ clip }));
          done.add(name);
        } catch (cause) {
          failed.push(`${name} (${look}): ${String(cause.message).split('\n').slice(0, 4).join(' ')}`);
          mkdirSync(at('target/failed'), { recursive: true });
          await page.screenshot({ path: at(`target/failed/${name}.png`) }).catch(() => {});
        } finally {
          await page.context().close();
        }
      }
    };
    await use({ base, dir, editor, shot, state: () => state });
    await editor.context().close();
  }, more);
}
const link = (page, name) => page.getByRole('link', { name, exact: true });
const nav = (page, name) => page.locator('.site-nav').getByRole('link', { name, exact: true }).click();
/** The rows of tabs on the screens of Settings and Design. */
const tab = (page, name) => page.locator('main').getByRole('link', { name, exact: true }).first().click();
const home = async (page, base) => { await page.goto(`${base}/editor/`); await page.locator('.home h1').waitFor(); };
const settings = async (page, base, ...path) => {
  await home(page, base);
  await nav(page, 'Settings');
  for (const name of path) await tab(page, name);
};
const topbar = (page, name) => button(page.locator('.topbar'), name).click();
const menu = async (page, name) => { await topbar(page, 'Menu'); await button(page.locator('.action-list'), name).click(); };

// The start.
await on(['run-install'], undefined, async ({ base, shot }) => {
  await shot('run-install', async (page) => {
    await page.goto(`${base}/editor/`);
    await page.getByLabel('Your name').fill('Rosa');
    await page.getByLabel('Email').fill(OWNER.email);
  });
});
for (const [name, starter, label] of [['run-portfolio', 'portfolio', 'Portfolio'], ['run-docs-site', 'handbook', 'Handbook']]) {
  await on([name], '', async ({ base, shot, editor }) => {
    await editor.goto(`${base}/editor/`);
    await editor.getByLabel('Site name').fill(starter === 'portfolio' ? 'Rosa Keller' : 'Shop handbook');
    await button(editor, 'More starting points').click();
    await editor.getByText(label, { exact: true }).first().click();
    await button(editor, 'Create site').click();
    await editor.locator('.home h1').waitFor();
    const { pages } = await call(editor, 'GET', '/api/editor/pages');
    for (const { id } of pages) await call(editor, 'POST', `/api/editor/pages/${id}/publish`, {});
    await shot(name, async (page) => { await page.goto(`${base}/`); }, { site: true });
  });
}
await on(['run-blog'], '', async ({ base, shot, editor }) => {
  await editor.goto(`${base}/editor/`);
  await editor.getByLabel('Site name').fill('Rosa writes');
  await editor.getByText('Blog', { exact: true }).first().click();
  await button(editor, 'Create site').click();
  await editor.locator('.home h1').waitFor();
  await nav(editor, 'Posts');
  await editor.getByRole('button', { name: 'New post' }).or(link(editor, 'New post')).first().click();
  await editor.locator('.item-title textarea').fill('Why peonies wait until May');
  await editor.keyboard.press('Tab');
  await editor.locator('.publish-split').getByRole('button', { name: 'Publish', exact: true }).click();
  const panel = editor.getByRole('dialog');
  await panel.waitFor();
  await button(panel, 'Publish').click();
  await editor.locator('.live-card').getByText(/^Published/).first().waitFor();
  const { pages } = await call(editor, 'GET', '/api/editor/pages');
  for (const { id } of pages) await call(editor, 'POST', `/api/editor/pages/${id}/publish`, {});
  await shot('run-blog', async (page) => {
    await page.goto(`${base}/`);
    await page.getByText('Why peonies wait until May').first().waitFor();
  }, { site: true });
});
await on(['run-first-site'], 'local-business', async ({ base, shot }) => {
  await shot('run-first-site', async (page) => {
    await home(page, base);
    await page.getByRole('region', { name: 'Put your site online' }).getByLabel('Phone').fill('020 7946 0321');
    await page.keyboard.press('Tab');
  });
});
await on(['run-move'], undefined, async ({ base, dir, shot }) => {
  let file;
  await withServer(BIN, async (old) => {
    const page = await open('light');
    await page.goto(`${old}/editor/`);
    await call(page, 'POST', '/api/auth/setup', OWNER);
    await call(page, 'POST', '/api/editor/pages', { title: 'Rosa Flowers', slug: '', starter: 'local-business' });
    await settings(page, old, 'Backups');
    await page.getByRole('button', { name: /Make a backup for another server/ }).click();
    await page.getByLabel(/password/i).first().fill(OWNER.password);
    const coming = page.waitForEvent('download');
    await page.getByRole('dialog').getByRole('button').last().click();
    file = at('target/move.tar.gz');
    await (await coming).saveAs(file);
    await page.context().close();
  });
  await shot('run-move', async (page) => {
    await page.goto(`${base}/editor/`);
    await page.getByText('Move a site here from another server').click();
    await page.locator('input[type=file]').setInputFiles(file);
    await page.getByRole('button', { name: 'Move it here' }).waitFor();
  });
});
await on(['run-wordpress', 'run-ghost', 'run-import'], '', async ({ base, shot }) => {
  const date = '2024-03-05 09:00:00';
  const wp = `<?xml version="1.0" encoding="UTF-8"?><rss version="2.0" xmlns:content="http://purl.org/rss/1.0/modules/content/" xmlns:excerpt="http://wordpress.org/export/1.2/excerpt/" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:wp="http://wordpress.org/export/1.2/"><channel><title>Rosa Flowers</title><link>https://old.rosaflowers.example</link><wp:wxr_version>1.2</wp:wxr_version><wp:base_site_url>https://old.rosaflowers.example</wp:base_site_url><wp:author><wp:author_login>rosa</wp:author_login><wp:author_display_name>Rosa</wp:author_display_name></wp:author>${
    [['Why peonies wait until May', 'post'], ['How to keep tulips upright', 'post'], ['Weddings', 'page'], ['About the shop', 'page']].map(([title, type], i) => `<item><title>${title}</title><link>https://old.rosaflowers.example/${title.toLowerCase().replace(/ /g, '-')}/</link><dc:creator>rosa</dc:creator><content:encoded><![CDATA[<!-- wp:paragraph --><p>Words about ${title.toLowerCase()}.</p><!-- /wp:paragraph -->]]></content:encoded><wp:post_id>${i + 10}</wp:post_id><wp:post_date>${date}</wp:post_date><wp:post_date_gmt>${date}</wp:post_date_gmt><wp:post_name>${title.toLowerCase().replace(/ /g, '-')}</wp:post_name><wp:status>publish</wp:status><wp:post_type>${type}</wp:post_type>${type === 'post' ? '<category domain="category" nicename="flowers"><![CDATA[Flowers]]></category>' : ''}</item>`).join('')
  }</channel></rss>`;
  const ghost = JSON.stringify({ db: [{ meta: { exported_on: 1709629200000, version: '6.0.0' }, data: {
    posts: ['Why peonies wait until May', 'How to keep tulips upright', 'About'].map((title, i) => ({ id: `${i + 1}`, title, slug: title.toLowerCase().replace(/ /g, '-'), html: `<p>Words about ${title.toLowerCase()}.</p>`, status: i === 1 ? 'draft' : 'published', type: i === 2 ? 'page' : 'post', published_at: '2024-03-05T09:00:00.000Z', created_at: '2024-03-05T09:00:00.000Z' })),
    tags: [{ id: '1', name: 'Flowers', slug: 'flowers' }], posts_tags: [{ post_id: '1', tag_id: '1' }],
    users: [{ id: '1', name: 'Rosa', slug: 'rosa', email: 'rosa@rosaflowers.example' }], posts_authors: [{ post_id: '1', author_id: '1' }], settings: [{ key: 'title', value: 'Rosa Flowers' }],
  } }] });
  const plan = async (page, name, text) => {
    await page.goto(`${base}/editor/`);
    await page.locator('h1').first().waitFor();
    if (await page.getByLabel('Site name').count()) {
      await page.getByLabel('Site name').fill('Rosa Flowers');
      await page.getByText('import your content').click();
    } else { await nav(page, 'Settings'); await tab(page, 'Import'); }
    await page.locator('input[type=file]').first().setInputFiles({ name, mimeType: 'application/octet-stream', buffer: Buffer.from(text) });
    await button(page, 'Upload and look inside').click();
    await button(page, 'Start the import').waitFor();
  };
  await shot('run-wordpress', (page) => plan(page, 'rosaflowers.xml', wp));
  await shot('run-ghost', (page) => plan(page, 'rosa.ghost.json', ghost));
  await shot('run-import', async (page, look) => {
    if (look !== LOOKS[0]) {
      await settings(page, base, 'Import');
      await page.getByRole('link', { name: /rosaflowers\.xml/ }).or(page.getByRole('button', { name: /rosaflowers\.xml/ })).first().click();
      return void await page.getByRole('heading', { name: 'Everything is here' }).waitFor();
    }
    await plan(page, 'rosaflowers.xml', wp);
    await button(page, 'Start the import').click();
    await page.getByRole('heading', { name: 'Everything is here' }).waitFor({ timeout: 30000 });
  });
});

// The site of a flower shop.
const FACTS = [['0555 0100', '020 7946 0321'], ['12 Garden Street', '12 Garden Street, Hove'], ['€14', '€12']];
const SHOP = ['write-change-a-text', 'write-swap-a-picture', 'write-sections', 'write-details', 'write-old-version', 'write-find', 'write-new-page', 'write-files', 'write-address', 'write-publish', 'write-later', 'write-google', 'write-claude', 'write-ai-help', 'write-show-a-draft', 'write-review', 'write-comments', 'write-together', 'write-translate', 'write-blocks',
  'run-team', 'run-backup', 'run-site-settings', 'run-mail', 'run-forms', 'run-statistics', 'run-sign-in', 'run-lost-access', 'run-roles', 'run-approval', 'run-identity-provider', 'run-support', 'run-activity', 'run-close', 'run-addons', 'run-hosts', 'build-design', 'build-phone', 'build-dark-mode', 'build-shared-parts', 'build-template-files', 'build-write-api', 'build-webhooks'];
await on(SHOP, 'local-business', async ({ base, editor, shot }) => {
  const { sites: [site] } = await call(editor, 'GET', '/api/editor/sites');
  const { pages } = await call(editor, 'GET', '/api/editor/pages');
  const prices = pages.find(({ slug }) => slug === 'prices').id;
  const read = async (id) => all((await call(editor, 'GET', `/api/editor/pages/${id}`)).root);
  const change = (who, id, patch) => call(who, 'POST', `/api/editor/sites/${site.id}/pages/${id}/changes`, { keep: true, patch });
  for (const { id } of pages) {
    const patch = [];
    for (const block of await read(id)) {
      for (const prop of ['text', 'label']) for (const [was, own] of FACTS) {
        if (block.props[prop]?.includes?.(was)) patch.push({ op: 'set', id: block.id, prop, value: block.props[prop].replace(was, own) });
      }
      if (block.props.href?.startsWith('tel:')) patch.push({ op: 'set', id: block.id, prop: 'href', value: 'tel:02079460321' });
    }
    if (patch.length) await change(editor, id, patch);
    await call(editor, 'POST', `/api/editor/pages/${id}/publish`, {});
  }
  const text = async (id, words) => (await read(id)).find((block) => wordsOf(block) === words)?.id;
  const roses = await text(prices, '€12');
  const reset = () => change(editor, prices, [{ op: 'set', id: roses, prop: 'text', value: '€12' }]);
  const type = async (page, words) => {
    await blockAt(page, roses).click();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type(words);
    await saved(page);
  };

  await shot('write-change-a-text', async (page) => {
    await home(page, base);
    await nav(page, 'Pages');
    await page.locator('.page-card').filter({ hasText: '/prices' }).getByRole('link').first().click();
    await canvasOf(page).locator('#hands').waitFor({ state: 'attached' });
    await type(page, '€15');
  }, { near: (page) => blockAt(page, roses) });
  await shot('write-old-version', async (page, look) => {
    await openEditor(page, base, prices, '#edit');
    await type(page, look === 'light' ? '€15' : '€16');
    await page.keyboard.press('Escape');
    await topbar(page, 'Publish');
    await page.locator('.live-card').getByRole('button', { name: 'Put the old version back online' }).waitFor();
    await menu(page, 'History');
    await page.getByRole('dialog', { name: 'History' }).frameLocator('iframe').first().locator('ins').first().waitFor();
  });
  await reset();
  await call(editor, 'POST', `/api/editor/pages/${prices}/publish`, {});
  await shot('write-swap-a-picture', async (page) => {
    await openEditor(page, base, prices, '#edit');
    await canvasOf(page).locator('#page img').first().click();
    await page.locator('.quick button').filter({ hasText: /^Change$/ }).click();
    await page.getByRole('dialog', { name: 'Choose a picture' }).waitFor();
  });
  await shot('write-sections', async (page) => {
    await openEditor(page, base, prices, '#edit');
    await button(page, 'Add a section').click();
  });
  await shot('write-blocks', async (page) => {
    await openEditor(page, base, prices, '#edit');
    await button(page, 'What our flowers cost 3 prices').or(page.locator('.quick-part > .quick-row')).first().click();
    await (await addHere(page)).waitFor();
  });
  await shot('write-details', async (page) => {
    await settings(page, base, 'Site');
    const own = page.getByRole('heading', { name: 'Your own details' });
    await own.scrollIntoViewIfNeeded();
    await own.evaluate((el) => el.scrollIntoView({ block: 'start' }));
  });
  await shot('write-find', async (page) => {
    await home(page, base);
    await page.keyboard.press('ControlOrMeta+k');
    await page.keyboard.type('79460321');
    await page.getByRole('dialog').getByText('79460321').or(page.getByRole('option')).first().waitFor();
    await page.waitForTimeout(800);
  });
  await shot('write-new-page', async (page, look) => {
    await home(page, base);
    await nav(page, 'Pages');
    await button(page, 'New page').click();
    const dialog = page.getByRole('dialog', { name: 'New page' });
    await dialog.getByLabel('Page title').fill(look === 'light' ? 'Weddings' : 'Funerals');
    await button(dialog, 'Create page').or(button(dialog, 'Create')).first().click();
    await canvasOf(page).locator('#page [contenteditable]:focus').waitFor();
    await page.keyboard.type('Tell us the date and the colours');
    await topbar(page, 'Publish');
    const panel = page.getByRole('dialog', { name: 'Put this page online' });
    await panel.getByLabel('Show in the menu').check();
  });
  await shot('write-files', async (page) => {
    await home(page, base);
    await send(page, payload('Price list 2027.pdf', 'application/pdf', pdf('Price list 2027')));
    await nav(page, 'Media');
    await page.getByText('Price list 2027.pdf').first().waitFor();
    await page.getByText('roses.jpg').first().click();
  }, { near: (page) => page.getByText('Price list 2027.pdf') });
  await shot('write-address', async (page) => {
    await home(page, base);
    await nav(page, 'Pages');
    const card = page.locator('.page-card').filter({ hasText: '/prices' });
    await card.hover();
    await card.getByRole('button', { name: /^More/ }).click();
  }, { near: (page) => page.getByText('Save as template') });
  await shot('write-publish', async (page, look) => {
    const { id } = await call(editor, 'POST', '/api/editor/pages', { title: 'Opening party', slug: `opening-party-${look}` });
    await openEditor(page, base, id, '#edit');
    await topbar(page, 'Publish');
    await page.getByRole('dialog').waitFor();
  });
  await shot('write-later', async (page) => {
    await openEditor(page, base, prices, '#edit');
    await type(page, '€13');
    await page.keyboard.press('Escape');
    const { id } = await call(editor, 'POST', '/api/editor/pages', { title: 'Easter', slug: `easter-${Date.now()}` });
    await openEditor(page, base, id, '#edit');
    await topbar(page, 'Publish');
    const panel = page.getByRole('dialog');
    await panel.getByLabel('On a day you choose').check();
    await panel.locator('input[type="datetime-local"]').fill('2027-03-28T08:00');
    await panel.getByRole('button', { name: /^Schedule/ }).waitFor();
    await panel.locator('input[type="datetime-local"]').scrollIntoViewIfNeeded();
  });
  await reset();
  await shot('write-google', async (page) => {
    await openEditor(page, base, prices, '#edit');
    await menu(page, 'Google and sharing');
    await page.getByRole('dialog').waitFor();
  });
  await shot('write-show-a-draft', async (page) => {
    await openEditor(page, base, prices, '#edit');
    await menu(page, 'Share a preview');
    await page.getByRole('button', { name: 'Create link' }).waitFor();
  });
  await shot('write-comments', async (page) => {
    await openEditor(page, base, prices, '#edit');
    await blockAt(page, roses).click();
    await menu(page, 'Comments');
    await button(page, 'Comment on block').click();
    await page.getByRole('textbox', { name: 'Comment' }).fill('Is this still right with the new supplier?');
  });
  // What an AI app suggests.
  if (wanted(['write-claude'])) {
    const app = await call(editor, 'POST', '/api/editor/connect/keys', { name: 'Claude', level: 'suggest', days: 30 });
    const ask = async (name, args) => {
      const answer = await fetch(`${base}/mcp`, {
        method: 'POST', headers: { authorization: `Bearer ${app.key}`, 'content-type': 'application/json', accept: 'application/json, text/event-stream' },
        body: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name, arguments: args } }),
      }).then((r) => r.json());
      const words = answer.result?.content?.[0]?.text;
      if (!words || answer.result.isError) throw new Error(`${name}: ${JSON.stringify(answer)}`);
      return words;
    };
    const found = await ask('find_content', { text: '€12' });
    const edits = found.split('\n').flatMap((line) => /^\S+#\S+/.exec(line) ?? []).map((where) => ({ at: where, do: 'replace_text', find: '€12', with: '€15' }));
    await ask('edit_content', { edits, note: 'Ten roses from €12 to €15' });
    await shot('write-claude', async (page) => {
      await home(page, base);
      await page.getByRole('link', { name: 'Review' }).or(page.getByRole('button', { name: 'Review' })).first().click();
      await page.locator('ins').first().waitFor();
    });
  }
  await shot('run-team', async (page) => {
    await settings(page, base, 'People');
    await page.getByRole('combobox').first().selectOption({ label: 'Editor · Edit and publish' }).catch(() => page.locator('main select').first().selectOption('editor'));
    await button(page, 'Create invite link').click();
    await page.getByRole('button', { name: 'Copy link' }).first().waitFor();
  }, { near: (page) => page.getByRole('button', { name: 'Copy link' }) });
  const ana = await join(browser, { base, editor }, 'editor', 'Ana');
  await button(ana, 'I’ve saved my key').click();
  const ben = await join(browser, { base, editor }, 'contributor', 'Ben');
  await button(ben, 'I’ve saved my key').click();
  await shot('write-review', async (page, look) => {
    await change(ben, prices, [{ op: 'set', id: roses, prop: 'text', value: look === 'light' ? '€15' : '€16' }]);
    await ben.goto('about:blank');
    await openEditor(ben, base, prices, '#edit');
    await topbar(ben, 'Send for review');
    await ben.getByRole('dialog').getByRole('button', { name: /^Send for review/ }).click();
    await ben.getByText('You sent it for review.').waitFor();
    await home(page, base);
    await page.getByRole('link', { name: 'Review' }).or(page.getByRole('button', { name: 'Review' })).first().click();
    await page.getByRole('button', { name: 'Approve', exact: true }).waitFor();
  }, { near: (page) => page.getByRole('button', { name: 'Approve', exact: true }), state: await ana.context().storageState() });
  await reset();
  await shot('write-together', async (page, look) => {
    await openEditor(page, base, prices, '#edit');
    await blockAt(page, roses).click();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('€15 for ten');
    await change(ana, prices, [{ op: 'set', id: roses, prop: 'text', value: look === 'light' ? '€14' : '€13' }]);
    await saved(page).catch(() => {});
    await page.getByRole('button', { name: 'Keep mine' }).waitFor();
  });
  await reset();
  await call(editor, 'POST', `/api/editor/pages/${prices}/publish`, {}).catch(() => {});

  // A stand-in for the provider would show made-up words of an AI. The picture shows where the key goes.
  await shot('write-ai-help', async (page) => {
    await settings(page, base, 'AI', 'AI settings');
    await page.getByLabel('API key').waitFor();
  });

  await shot('run-backup', async (page) => {
    await settings(page, base, 'Backups');
    const coming = page.waitForEvent('download');
    await button(page, 'Create and download').click();
    await coming;
  }, { size: { width: 1160, height: 640 } });
  await shot('run-site-settings', async (page) => {
    await settings(page, base, 'Site');
    await page.getByLabel('Web address of the site').fill('https://www.rosaflowers.example');
  });
  await shot('run-mail', async (page) => {
    await settings(page, base, 'Connections', 'Mail');
    await page.getByLabel('Send email notifications').check();
    await page.getByLabel('From address').fill('hello@rosaflowers.example');
    await page.getByLabel('Host').fill('mail.rosaflowers.example');
  });
  await shot('run-forms', async (page, look) => {
    const { forms } = await call(editor, 'GET', `/api/editor/sites/${site.id}/forms`);
    if (look === LOOKS[0]) for (const [who, what] of [['Mara Lind', 'Flowers for a wedding on 5 June, for about 60 people.'], ['Tom Reed', 'Do you deliver to Brighton on Saturdays?']]) {
      const body = new URLSearchParams([['field0', who], ['field1', `${who.split(' ')[0].toLowerCase()}@example.com`], ['field2', what]]);
      await fetch(`${base}/forms/${forms[0].id}`, { method: 'POST', body, headers: { origin: base }, redirect: 'manual' });
    }
    await home(page, base);
    await page.locator('.site-nav a').filter({ hasText: 'Messages' }).click();
    await page.getByText('Mara Lind').first().waitFor();
  });
  await shot('run-statistics', async (page, look) => {
    await home(page, base);
    await page.locator('.home-statistics').click();
    if (look === LOOKS[0]) {
      await button(page, 'Count visits').click();
      const visitor = await open('light');
      for (const path of ['/', '/prices/', '/contact/', '/prices/']) { await visitor.goto(base + path); await visitor.waitForTimeout(400); }
      await visitor.context().close();
      await page.waitForTimeout(1200);
      await page.reload();
    }
    await page.getByText('Views by page').first().waitFor();
  });
  await shot('run-sign-in', async (page) => {
    await page.goto(`${base}/editor/?tab=Account`);
    await page.getByText('Two-step sign-in').first().click();
    await page.getByLabel(/password/i).first().fill(OWNER.password);
    await page.keyboard.press('Enter');
    await page.getByLabel(/code/i).first().waitFor();
  }, { near: (page) => page.getByLabel(/code/i) });
  await shot('run-lost-access', async (page) => {
    await page.goto(`${base}/editor/`);
    await page.getByRole('button', { name: /recovery key/ }).or(page.getByRole('link', { name: /recovery key/ })).first().click();
  }, { state: { cookies: [], origins: [] } });
  await shot('run-roles', async (page) => {
    await settings(page, base, 'People');
    await button(page, 'Roles of your own').click();
    await page.getByRole('button', { name: /New role|Make a role|Add a role/ }).first().click();
    await page.getByRole('textbox').first().fill('Branch manager');
  });
  await shot('run-approval', async (page) => {
    await settings(page, base, 'Site');
    await page.getByLabel('Require approval before publishing').evaluate((el) => el.scrollIntoView({ block: 'center' }));
  }, { near: (page) => page.getByLabel('Require approval before publishing') });
  await shot('run-identity-provider', async (page) => {
    await settings(page, base, 'People');
    await page.getByText('Sessions and identity provider').first().click();
    await page.getByText('Set up a provider').first().click();
    await page.getByLabel('Issuer').first().fill('https://accounts.google.com');
  });
  await shot('run-support', async (page) => {
    await settings(page, base, 'People');
    await button(page, 'Let somebody in').click();
    await page.getByLabel('Name of the person').fill('Kim, from the web agency');
    await page.getByLabel('What they come for').fill('The menu is too wide on phones');
    await page.getByRole('heading', { name: 'Access for support' }).evaluate((el) => el.scrollIntoView({ block: 'start' }));
  });
  await shot('run-activity', async (page) => {
    await settings(page, base, 'Activity', 'Audit log');
    await page.getByText('Page published').first().waitFor();
  });
  await shot('run-close', async (page) => {
    await settings(page, base, 'Site');
    const close = page.getByText('Close the site for a while').first();
    await close.click();
    await page.getByText('Nobody can change anything').first().evaluate((el) => el.scrollIntoView({ block: 'center' }));
  }, { near: (page) => page.getByText('Nobody can change anything') });
  await shot('run-hosts', async (page) => {
    await settings(page, base, 'Site');
    const deploy = page.getByText('Deploy', { exact: true }).first();
    await deploy.click();
    await page.getByText('Cloudflare Pages').first().waitFor();
  }, { near: (page) => page.getByText('Cloudflare Pages') });
  await shot('run-addons', async (page) => {
    await settings(page, base, 'Add-ons');
    await page.getByRole('button', { name: 'Tools', exact: true }).or(page.getByRole('radio', { name: 'Tools' })).or(page.getByRole('tab', { name: 'Tools' })).first().click();
  });
  await shot('build-design', async (page) => {
    await openEditor(page, base, prices, '#design');
    await blockAt(page, roses).click();
  }, { near: (page) => blockAt(page, roses) });
  await shot('build-phone', async (page) => {
    await openEditor(page, base, prices, '#design');
    await menu(page, 'Phone (390px)');
    await page.keyboard.press('Escape');
    await blockAt(page, roses).click();
  }, { near: (page) => blockAt(page, roses) });
  await shot('build-dark-mode', async (page) => {
    await home(page, base);
    await nav(page, 'Design');
    await tab(page, 'Colors and fonts');
    await page.getByLabel('Visitors see dark colors').selectOption({ label: 'When their device is dark' });
    await page.getByRole('heading', { name: 'Dark mode' }).evaluate((el) => el.scrollIntoView({ block: 'center' }));
  }, { near: (page) => page.getByLabel('Visitors see dark colors') });
  await shot('build-shared-parts', async (page) => {
    await home(page, base);
    await nav(page, 'Design');
    await tab(page, 'Menu and footer');
    await page.getByRole('heading', { name: 'Header' }).waitFor();
  });
  await shot('build-template-files', async (page) => {
    await home(page, base);
    await nav(page, 'Design');
    await tab(page, 'Layouts');
    await button(page, 'Make a template file').click();
    await page.getByRole('dialog').getByLabel('Name').fill('Flower shop');
    await page.getByRole('dialog').getByLabel('What it is for').fill('A shop with prices, pictures and a form');
  });
  await shot('build-write-api', async (page) => {
    await settings(page, base, 'Connections', 'API keys');
    await button(page, 'Make an API key').click();
    await page.getByLabel(/name/i).first().fill('Website');
  });
  await shot('build-webhooks', async (page) => {
    await settings(page, base, 'Connections', 'Webhooks');
    await button(page, 'New webhook').click();
  });
  if (wanted(['write-translate'])) {
    await call(editor, 'PATCH', `/api/editor/sites/${site.id}`, { languages: ['fr'] }).catch((cause) => failed.push(`write-translate: ${cause.message}`));
    await shot('write-translate', async (page) => {
      await home(page, base);
      await nav(page, 'Pages');
      await page.getByRole('link', { name: 'Languages' }).or(page.getByRole('button', { name: 'Languages' })).first().click();
      await page.getByRole('link', { name: /^Translate/ }).or(page.getByRole('button', { name: /^Translate/ })).first().click();
    });
  }
});

// The site of somebody who writes.
await on(['write-write-a-post', 'write-writing', 'write-long-list', 'write-releases', 'build-content-types', 'build-layouts'], 'blog', async ({ base, editor, shot }) => {
  const { sites: [site] } = await call(editor, 'GET', '/api/editor/sites');
  const { collections } = await call(editor, 'GET', `/api/editor/sites/${site.id}/collections`);
  const posts = collections.find(({ slug }) => slug === 'posts').id;
  const { pages } = await call(editor, 'GET', '/api/editor/pages');
  for (const { id } of pages) await call(editor, 'POST', `/api/editor/pages/${id}/publish`, {});
  const fresh = async (page, title) => {
    await home(page, base);
    await nav(page, 'Posts');
    await page.getByRole('button', { name: 'New post' }).or(link(page, 'New post')).first().click();
    await page.locator('.item-title textarea').fill(title);
  };
  await shot('write-long-list', async (page) => {
    await home(page, base);
    await nav(page, 'Posts');
    await page.locator('.grid-row').nth(2).waitFor();
    for (const n of [0, 1, 2]) await page.locator('.grid-row').nth(n).getByRole('checkbox').check();
  });
  await shot('write-write-a-post', async (page) => {
    await fresh(page, 'Why peonies wait until May');
    await page.locator('.ProseMirror').first().click();
    await page.keyboard.type('Peonies need a cold winter. Without it they make leaves and no flowers.');
    await page.waitForTimeout(800);
  }, { near: (page) => page.locator('.ProseMirror') });
  await shot('write-writing', async (page) => {
    await fresh(page, 'How to keep tulips upright');
    await page.locator('.ProseMirror').first().click();
    await page.keyboard.type('Tulips go on growing in the vase.');
    await page.keyboard.press('Enter');
    await page.keyboard.type('/');
    await page.waitForTimeout(500);
  }, { near: (page) => page.locator('.ProseMirror') });
  await shot('write-releases', async (page, look) => {
    await home(page, base);
    await nav(page, 'Posts');
    await page.getByRole('link', { name: 'Calendar' }).or(page.getByRole('button', { name: 'Calendar' })).first().click();
    if (look !== LOOKS[0]) {
      await page.getByRole('link', { name: /Spring/ }).first().click();
      await button(page, 'Delete').click();
      await button(page.getByRole('dialog'), 'Delete').click();
    }
    await button(page, 'New release').click();
    await page.getByRole('dialog').getByRole('textbox').first().fill('Spring');
    await page.keyboard.press('Enter');
    await button(page, 'Add drafts').click();
    const dialog = page.getByRole('dialog').last();
    for (const title of ['How to stop a chair', 'The list on the fridge']) await dialog.getByRole('checkbox', { name: title }).check();
    await dialog.getByRole('button', { name: /^Add/ }).last().click();
    await button(page, 'Check whether it could go online').click();
    await button(page, 'Publish now').waitFor();
  });
  await shot('build-content-types', async (page) => {
    await home(page, base);
    await nav(page, 'Design');
    await tab(page, 'Content types');
    await page.getByRole('button', { name: /^More .*Posts/ }).click();
    await page.getByText('Edit fields', { exact: true }).click();
    await button(page, 'Add a field').waitFor();
  });
  await shot('build-layouts', async (page) => {
    await home(page, base);
    await nav(page, 'Design');
    await tab(page, 'Layouts');
    await page.getByRole('link', { name: /^Post page/ }).click();
    await canvasOf(page).locator('#page [data-node-id]').first().waitFor();
  });
});
await on(['run-locations'], 'chain', async ({ base, editor, shot }) => {
  const { sites: [site] } = await call(editor, 'GET', '/api/editor/sites');
  const { collections } = await call(editor, 'GET', `/api/editor/sites/${site.id}/collections`);
  for (const { id, slug } of collections) {
    const { items } = await call(editor, 'GET', `/api/editor/sites/${site.id}/items?collection=${slug}&limit=50`);
    if (items.length) await call(editor, 'POST', `/api/editor/collections/${id}/items/bulk`, { action: 'publish', ids: items.map((item) => item.id) });
  }
  for (const { id } of (await call(editor, 'GET', '/api/editor/pages')).pages) await call(editor, 'POST', `/api/editor/pages/${id}/publish`, {});
  await shot('run-locations', async (page) => {
    await home(page, base);
    await nav(page, 'Shops');
    await button(page, 'Change for many').click();
    const dialog = page.getByRole('dialog');
    await dialog.getByLabel('What changes?').selectOption('price');
    await dialog.getByLabel('Service').selectOption({ index: 1 });
    await dialog.getByLabel('New price').fill('from €65');
    await button(dialog, 'See what changes').click();
    await dialog.getByRole('group', { name: 'How it looks at' }).waitFor();
  });
});
await on(['run-brand-network'], 'local-business', async ({ base, shot, editor }) => {
  const { sites: [site] } = await call(editor, 'GET', '/api/editor/sites');
  await call(editor, 'POST', `/api/editor/sites/${site.id}/extensions/brand/install`, {}).catch((cause) => failed.push(`run-brand-network: ${cause.message}`));
  await shot('run-brand-network', async (page) => {
    await home(page, base);
    await nav(page, 'Locations');
    await page.getByRole('button', { name: 'Make this head office' }).or(button(page, 'Send a change')).first().waitFor();
    if (await button(page, 'Make this head office').count()) {
      await page.getByLabel('Name of the brand').fill('Rosa Flowers');
      await button(page, 'Make this head office').click();
      await button(page, 'New location').click();
      const form = page.getByRole('dialog', { name: 'New location' });
      await form.getByLabel('Name', { exact: true }).fill('Hove');
      await button(form, 'Add location').click();
      await button(page, 'I have it').click();
    }
    await button(page, 'Send a change').waitFor();
  });
}, ['--brand-local']);

await browser.close();
console.log(`${done.size} pictures in ${OUT}`);
if (failed.length) { console.error(failed.join('\n')); process.exitCode = 1; }
