// Moving a site in: an export is chosen, looked at, imported, seen by visitors and taken back.
import { readdirSync, readFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import type { Browser, Page } from 'playwright-core';
import { call, withSite } from './parity.ts';
import { zipStore } from './zip.ts';

const post = (id: number, title: string, slug: string, day: number, body: string, status = 'publish', type = 'post') => `<item>
<title>${title}</title><link>https://old.example/${type === 'post' ? '2024/03/' : ''}${slug}/</link><dc:creator><![CDATA[mara]]></dc:creator>
<content:encoded><![CDATA[${body}]]></content:encoded><excerpt:encoded><![CDATA[]]></excerpt:encoded>
<wp:post_id>${id}</wp:post_id><wp:post_date>2024-03-0${day} 09:00:00</wp:post_date><wp:post_date_gmt>2024-03-0${day} 09:00:00</wp:post_date_gmt>
<wp:post_name>${slug}</wp:post_name><wp:status>${status}</wp:status><wp:post_parent>0</wp:post_parent><wp:post_type>${type}</wp:post_type>
${type === 'post' ? '<category domain="category" nicename="joinery"><![CDATA[Joinery]]></category>' : ''}</item>`;

const WORDPRESS = `<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:excerpt="http://wordpress.org/export/1.2/excerpt/" xmlns:content="http://purl.org/rss/1.0/modules/content/" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:wp="http://wordpress.org/export/1.2/">
<channel><title>Oak and Tide</title><link>https://old.example</link><wp:wxr_version>1.2</wp:wxr_version>
<wp:base_site_url>https://old.example</wp:base_site_url><wp:base_blog_url>https://old.example</wp:base_blog_url>
<wp:author><wp:author_id>1</wp:author_id><wp:author_login>mara</wp:author_login><wp:author_display_name>Mara Lind</wp:author_display_name></wp:author>
<wp:category><wp:term_id>1</wp:term_id><wp:category_nicename>joinery</wp:category_nicename><wp:cat_name>Joinery</wp:cat_name></wp:category>
${post(1, 'Choosing oak', 'choosing-oak', 1, '<p>Look at the grain.</p>')}
${post(2, 'Cutting a joint', 'cutting-a-joint', 2, '<p>First <a href="https://old.example/2024/03/choosing-oak/">choose oak</a>.</p>[old-slider id="3"]')}
${post(3, 'Half an idea', 'half-an-idea', 3, '<p>Not yet.</p>', 'draft')}
${post(4, 'Our workshop', 'workshop', 4, '<p>By the harbour.</p>', 'publish', 'page')}
</channel></rss>`;

const page = (title: string, body: string) => Buffer.from(`<!doctype html><html><head><title>${title}</title></head><body><section><h1>${title}</h1>${body}</section></body></html>`);

async function choose(editor: Page, base: string, name: string, mimeType: string, buffer: Buffer): Promise<void> {
  await editor.goto(`${base}/editor/?tab=Import`);
  await editor.locator('main input[type=file]').setInputFiles({ name, mimeType, buffer });
  await editor.getByRole('button', { name: 'Upload and look inside' }).click();
  await editor.getByRole('heading', { name: 'What visitors see' }).waitFor();
}

async function run(editor: Page): Promise<void> {
  await editor.getByRole('button', { name: 'Start the import' }).click();
  // What is not as it was before is listed below it.
  await editor.getByRole('heading', { name: /^(Everything is here|The import is finished)/ }).waitFor();
}

export function moveIn(browser: Browser, bin: string) {
  return withSite(browser, bin, 'blank', async ({ base, editor, visitor }) => {
    const seen = async (path: string) => {
      const response = await visitor.goto(base + path);
      return `${response?.status()} ${new URL(visitor.url()).pathname}`;
    };
    await choose(editor, base, 'oak.xml', 'text/xml', Buffer.from(WORDPRESS));
    const found = await editor.getByText('Nothing has changed on your site yet.').innerText();
    const before = await seen('/posts/');
    await run(editor);

    // The list, a page, and an old address.
    const list = await seen('/posts/');
    const titles = await visitor.getByRole('heading', { level: 2 }).allInnerTexts();
    const menu = await visitor.getByRole('banner').getByRole('link').allInnerTexts();
    const about = await seen('/workshop/');
    await seen('/2024/03/choosing-oak/');
    const old = new URL(visitor.url()).pathname;
    const remark = await editor.getByRole('heading', { name: /old-slider/ }).innerText();

    // The address of the old site is suggested. With it there is a sitemap.
    await editor.getByRole('button', { name: 'Save address' }).click();
    await editor.getByRole('heading', { name: 'The web address is set' }).waitFor();
    const sitemap = await seen('/sitemap.xml');

    // The same export again: all of it is here.
    await choose(editor, base, 'oak.xml', 'text/xml', Buffer.from(WORDPRESS));
    const again = await editor.getByRole('alert').innerText();
    await editor.goto(`${base}/editor/?tab=Import`);
    await editor.getByRole('row', { name: /Imported/ }).getByRole('link').click();

    // Somebody put the draft of the old site online. That is named before anything goes.
    const takeBack = async () => {
      await editor.locator('main').getByRole('button', { name: 'Take this import back' }).click();
      await editor.getByRole('dialog').getByRole('button', { name: 'Take it back' }).click();
    };
    const { sites } = await call<{ sites: { id: string }[] }>(editor, 'GET', '/api/editor/sites');
    const { collections } = await call<{ collections: { id: string; name: string }[] }>(editor, 'GET', `/api/editor/sites/${sites[0].id}/collections`);
    const posts = collections.find(({ name }) => name === 'Posts')!.id;
    const { items } = await call<{ items: { id: string; slug: string }[] }>(editor, 'GET', `/api/editor/collections/${posts}/items`);
    const idea = `/api/editor/items/${items.find(({ slug }) => slug === 'half-an-idea')!.id}`;
    await call(editor, 'POST', `${idea}/publish`);
    await takeBack();
    const stays = editor.getByRole('dialog', { name: 'This import stays for now' });
    await stays.waitFor();
    const why = await stays.getByRole('listitem').allInnerTexts();
    await editor.keyboard.press('Escape');
    await call(editor, 'POST', `${idea}/unpublish`);
    await takeBack();
    await editor.getByRole('heading', { name: 'This import was taken back' }).waitFor();
    const after = await seen('/posts/');

    // Files of a site that all sit in one folder.
    const zip = zipStore([
      { name: 'my-site/index.html', data: page('Harbour Bakery', '<p>Bread since 1974. <a href="about.html">Who we are</a></p>') },
      { name: 'my-site/about.html', data: page('Three bakers', '<p>And an oven.</p>') },
    ]);
    await choose(editor, base, 'site.zip', 'application/zip', zip);
    await run(editor);
    const front = await seen('/');
    await visitor.getByRole('link', { name: 'Who we are' }).click();
    const inside = await visitor.getByRole('heading', { level: 1 }).innerText();
    return { found, before, list, titles, menu, sitemap, again, about, old, remark, why, after, front, inside };
  });
}

const SHEET = `title,date,price,body
Oak stool,2023-05-04,"49,50",A stool made of oak.
Ash bench,2023-08-19,"120,00",A bench made of ash.
,2023-09-02,"80,00",A shelf that has no name yet.
`;

/** A spreadsheet goes into the posts of a site, and into a collection of its own. */
export function moveSheet(browser: Browser, bin: string) {
  return withSite(browser, bin, 'blog', async ({ base, editor, visitor }) => {
    const status = async (path: string) => (await visitor.goto(base + path))?.status();
    const csv = Buffer.from(SHEET);
    const isPlanned = () => editor.getByText('You can take it back afterwards.').waitFor();

    // A file that is no export leaves the list again.
    await editor.goto(`${base}/editor/?tab=Import`);
    await editor.locator('main input[type=file]').setInputFiles({ name: 'photo.bin', mimeType: 'application/octet-stream', buffer: Buffer.from('nothing to read') });
    await editor.getByRole('button', { name: 'Upload and look inside' }).click();
    await editor.getByText('Stopped').waitFor();
    await editor.locator('a.screen-back').click();
    await editor.getByRole('button', { name: 'Delete photo.bin' }).click();
    await editor.getByRole('dialog').getByRole('button', { name: 'Throw away' }).click();
    await editor.getByRole('link', { name: 'photo.bin' }).waitFor({ state: 'detached' });

    await choose(editor, base, 'stools.csv', 'text/csv', csv);
    await editor.getByLabel('Name', { exact: true }).fill('Furniture');
    await editor.getByLabel('Name of one item').fill('Piece');
    await editor.getByRole('heading', { name: 'Furniture' }).waitFor();
    await editor.getByText('Fields', { exact: true }).click();
    const date = await editor.getByLabel('Where Date goes').inputValue();
    await editor.getByLabel('Type of Price').selectOption('number');
    await editor.getByRole('row', { name: /Price Number/ }).waitFor();
    await editor.getByLabel(/items of Furniture were public/).check();
    await editor.getByText('2 items and pages go online').waitFor();
    await isPlanned();
    const planned = await editor.locator('.import-notes').getByText('Item line 4').count();
    await run(editor);
    const own = await status('/furniture/oak-stool/');
    // The row without a title is here, but not for visitors.
    const nameless = [planned, await editor.getByText(/came in as a draft: Item line 4/).count(), await status('/furniture/item-line-4/')];

    // The list of the posts is a draft of the starter: the report says so, and publishes it with the front page.
    await choose(editor, base, 'stools.csv', 'text/csv', csv);
    await editor.getByLabel('Where Stools go').selectOption({ label: 'Add to Posts' });
    await editor.getByLabel(/items of Stools were public/).check();
    await editor.getByText('2 items and pages go online').waitFor();
    await isPlanned();
    await run(editor);
    const before = await status('/blog/');
    const step = editor.getByRole('listitem').filter({ hasText: 'Publish the page /blog/' });
    await step.getByRole('button', { name: 'Publish it' }).click();
    const ask = editor.getByRole('dialog', { name: 'Publish the page /blog/?' });
    const too = ask.getByRole('group', { name: 'Also publish' }).locator('label');
    await too.first().waitFor();
    const together = await too.allInnerTexts();
    await ask.getByRole('button', { name: 'Publish', exact: true }).click();
    await step.waitFor({ state: 'detached' });
    const after = await status('/blog/');
    const shown = await visitor.getByText('Oak stool').count();
    return { date, own, nameless, before, together, after, shown };
  });
}

const NETWORK = resolve(import.meta.dirname, '../../crates/gesso-server/tests/fixtures/import/network');

/** A dentist with twelve locations, each with a website: one site afterwards, and a decision about each difference. */
export function moveNetwork(browser: Browser, bin: string, shot: (page: Page, name: string) => Promise<unknown> = async () => {}) {
  return withSite(browser, bin, 'blank', async ({ base, editor, visitor }) => {
    const names = readdirSync(NETWORK).filter((name) => name.endsWith('.xml'));
    await choose(editor, base, 'brightside.zip', 'application/zip', zipStore(names.map((name) => ({ name, data: readFileSync(join(NETWORK, name)) }))));
    const different = editor.locator('section', { has: editor.getByRole('heading', { name: 'What is different at one location' }) });
    const questions = await different.locator('summary').allInnerTexts();
    const denver = different.locator('details', { hasText: 'Braces is not offered' }).locator('label', { hasText: 'Denver' }).getByRole('combobox');
    await denver.selectOption({ label: 'Like the others' });
    await shot(editor, 'review');
    // The test asks no other server for pictures.
    for (const host of await editor.getByRole('group', { name: 'Fetch files from' }).getByRole('checkbox').all()) await host.uncheck();
    await editor.getByText('You can take it back afterwards.').waitFor();
    await run(editor);
    const read = async (path: string) => {
      const response = await visitor.goto(base + path);
      return { status: response?.status(), path: new URL(visitor.url()).pathname, text: await visitor.locator('body').innerText() };
    };
    const [one, two, three] = [await read('/denver/'), await read('/locations/tucson/'), await read('/locations/seattle/')];
    const old = one.path;
    const pages = editor.locator('section', { has: editor.getByRole('heading', { name: 'Old and new beside each other' }) });
    const compared = await pages.getByRole('listitem').count();
    await shot(editor, 'done');
    // What head office works with afterwards: the same screen as for a chain that began here.
    await editor.getByRole('link', { name: 'Open Locations' }).click();
    const office = editor.locator('main');
    await office.getByText('12 locations', { exact: true }).waitFor();
    // The menu knows about them by itself.
    await editor.getByRole('navigation').getByRole('link', { name: 'Locations', exact: true }).first().waitFor();
    await shot(editor, 'locations');
    await editor.goto(`${base}/editor/?tab=Locations&view=services`);
    const tucson = office.getByRole('row', { name: /Tucson/ }).getByRole('checkbox', { name: /^Braces/ });
    await tucson.waitFor();
    const offered = [await tucson.isChecked(), await office.getByRole('checkbox', { name: /^Braces/, checked: true }).count()];
    await shot(editor, 'services');
    await editor.goto(`${base}/editor/?tab=Locations&view=added`);
    await office.getByRole('heading', { name: 'Sections' }).waitFor();
    await shot(editor, 'added');
    return {
      questions, old, compared, offered,
      braces: [one, two].map(({ text }) => text.includes('Braces')),
      price: three.text.includes('$140'),
    };
  });
}
