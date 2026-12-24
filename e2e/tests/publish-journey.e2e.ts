// Publish from the editor, then check HTML, SEO tags, sitemap, and redirects.
import { execFileSync } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { createPage, ensureWorkspace, uniqueSlug } from '../support/workspace.ts';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');

function dataDir(): string {
  const recorded = join(ROOT, 'e2e/.e2e/data-dir');
  if (!existsSync(recorded)) throw new Error('e2e data directory was not recorded');
  const dir = readFileSync(recorded, 'utf8').trim();
  if (!existsSync(join(dir, 'gesso.db'))) throw new Error('gesso.db missing in ' + dir);
  return dir;
}

test('publish a nested page and export HTML, SEO tags, sitemap, and redirects', async ({
  app,
  screen,
  browser,
}) => {
  await ensureWorkspace(app, screen, 'Publish Journey');
  const slug = `work/${uniqueSlug('launch')}`;
  const alias = uniqueSlug('old-launch');
  await createPage(screen, 'Launch', slug);
  await screen.getByRole('button', 'Publish').tap();
  await expect(screen.getByRole('dialog', 'Put this page online')).toBeVisible();
  await screen.getByRole('button', 'Not yet').tap();
  await screen.getByRole('button', 'Menu').tap();
  await screen.getByRole('button', 'Google and sharing').tap();
  await screen.getByLabel('Name in search results').fill('Launch at North Studio');
  await screen.getByLabel('Short description').fill('The launch page for North Studio.');
  await screen.getByLabel('Addresses that lead here').fill(`${alias}\n/2019/${alias}/My_Launch.html`);
  await screen.getByRole('button', 'Save').tap();
  await browser.locator(':text("Saved in the draft.")').first().waitFor();
  await screen.getByRole('button', 'Close dialog').tap();
  await screen.getByRole('button', 'Publish').tap();
  await browser.locator('.publish-panel .panel-foot .g-button--primary').click();
  await browser.locator('.live-card:has-text("Published.")').waitFor();
  await screen.getByRole('button', 'Menu').tap();
  await expect(screen.getByRole('button', 'Unpublish')).toBeVisible();

  const origin = process.env.APP_URL ?? 'http://localhost:4898';
  const published = await fetch(`${origin}/api/v1/pages/${slug}`);
  expect(published.ok).toBe(true);
  const body = (await published.json()) as { data: { title: string } };
  expect(body.data.title).toBe('Launch');

  const out = mkdtempSync(join(tmpdir(), 'gesso-publish-journey-'));
  try {
    execFileSync(BIN, ['publish', '--data-dir', dataDir(), '--out', out, '--base-url', 'https://north.test'], {
      stdio: 'pipe',
    });
    const html = readFileSync(join(out, slug, 'index.html'), 'utf8');
    expect(html).toContain('<title>Launch at North Studio</title>');
    expect(html).toContain('content="The launch page for North Studio."');
    expect(html).toMatch(/<h1[^>]*>Launch<\/h1>/);
    // Another test turns page views on, and this folder is served by Gesso's own server too.
    const views = /<script type="module" src="\/media\/gesso\/metrics-[0-9a-f]+\.js"[^>]*><\/script>/;
    // Where the site has a page /work/, search engines also get the way to this one. That is data, not code.
    const crumbs = /<script type="application\/ld\+json">(\{[^<]*"BreadcrumbList"[^<]*\})<\/script>/;
    expect(html.replace(views, '').replace(crumbs, '')).not.toContain('<script');
    const sitemap = readFileSync(join(out, 'sitemap.xml'), 'utf8');
    expect(sitemap).toContain(`<loc>https://north.test/${slug}/</loc>`);
    const rules = readFileSync(join(out, '_redirects'), 'utf8');
    expect(rules).toContain(`/${alias}/ /${slug}/ 301!`);
    expect(rules).toContain(`/2019/${alias}/My_Launch.html /${slug}/ 301!`);
    const bounce = readFileSync(join(out, alias, 'index.html'), 'utf8');
    expect(bounce).toContain(`0;url=/${slug}/`);
  } finally {
    rmSync(out, { recursive: true, force: true });
  }
});
