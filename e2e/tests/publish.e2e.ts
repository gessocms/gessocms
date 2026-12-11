// Publish end to end: seed a database, run `gesso publish --out`, open the
// static output in the browser, and check it shows published content only.
//
// Needs the gesso binary (CI builds it with `cargo build -p gesso-server`).
// Override the path with GESSO_BIN.
import { test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { execFileSync, spawn } from 'node:child_process';
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, normalize, resolve, sep } from 'node:path';
import { DatabaseSync } from 'node:sqlite';

const ROOT = resolve(import.meta.dirname, '..', '..');
const BIN =
  process.env.GESSO_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(ROOT, 'target'), 'debug', 'gesso');
const MIGRATIONS = readdirSync(join(ROOT, 'crates/gesso-db/migrations')).filter((f) => f.endsWith('.sql')).length;

const ulid = (n: number) => '01J' + String(n).padStart(23, '0');

/** Start the server once so it creates the database and runs migrations. */
async function createDatabase(dataDir: string): Promise<string> {
  const db = join(dataDir, 'gesso.db');
  const server = spawn(BIN, ['--data-dir', dataDir, '--addr', '127.0.0.1:0'], { stdio: 'ignore' });
  try {
    for (let i = 0; i < 300; i++) {
      if (existsSync(db)) {
        try {
          const conn = new DatabaseSync(db, { readOnly: true });
          const row = conn.prepare('SELECT COUNT(*) AS n FROM _sqlx_migrations WHERE success = 1').get() as { n: number };
          conn.close();
          if (row.n >= MIGRATIONS) return db;
        } catch {
          // not migrated yet
        }
      }
      await new Promise((r) => setTimeout(r, 100));
    }
    throw new Error('database was not created');
  } finally {
    server.kill('SIGTERM');
    await new Promise((r) => server.once('exit', r));
  }
}

const tree = {
  id: 'root',
  kind: 'page',
  props: {},
  children: [
    {
      id: 'hero',
      kind: 'section',
      props: { padding: 64 },
      children: [
        { id: 'hero-title', kind: 'heading', props: { text: 'Make something quiet.', level: 1 }, children: [] },
        { id: 'hero-cta', kind: 'button', props: { label: 'Get started', href: '/start' }, children: [] },
      ],
    },
    {
      id: 'list',
      kind: 'collection-list',
      binding: { collection: 'posts', field: 'title' },
      children: [{ id: 'post', kind: 'heading', props: { level: 2 }, binding: { collection: 'posts', field: 'title' }, children: [] }],
    },
  ],
};

function seed(db: string): void {
  const conn = new DatabaseSync(db);
  const site = ulid(1);
  const posts = ulid(2);
  conn.prepare("INSERT INTO sites (id, name, domain, settings_json, created_at) VALUES (?, 'Acme', 'acme.test', '{}', 1)").run(site);
  conn.prepare("INSERT INTO collections (id, site_id, name, slug) VALUES (?, ?, 'Posts', 'posts')").run(posts, site);
  conn
    .prepare("INSERT INTO fields (id, collection_id, name, key, type, required, position) VALUES (?, ?, 'Title', 'title', 'text', 1, 0)")
    .run(ulid(3), posts);
  const item = conn.prepare('INSERT INTO items (id, collection_id, slug, data_json, status, updated_at) VALUES (?, ?, ?, ?, ?, 1)');
  item.run(ulid(10), posts, 'alpha', JSON.stringify({ title: 'Alpha post' }), 'published');
  item.run(ulid(11), posts, 'beta', JSON.stringify({ title: 'Beta post' }), 'published');
  item.run(ulid(12), posts, 'secret', JSON.stringify({ title: 'SECRET draft post' }), 'draft');

  const page = conn.prepare(
    `INSERT INTO pages (id, site_id, slug, title, tree_json, seo_json, updated_at,
       published_slug, published_title, published_tree_json, published_seo_json, published_at)
     VALUES (?, ?, ?, ?, ?, '{}', 1, ?, ?, ?, '{}', ?)`,
  );
  const about = { id: 'root', kind: 'page', children: [{ id: 't', kind: 'text', props: { text: 'About Acme' } }] };
  page.run(ulid(20), site, '', 'Home', JSON.stringify(tree), '', 'Home', JSON.stringify(tree), Date.now());
  // Published "About", with a newer draft that must not appear.
  const draft = { id: 'root', kind: 'page', children: [{ id: 't', kind: 'text', props: { text: 'SECRET draft text' } }] };
  page.run(ulid(21), site, 'about', 'SECRET title', JSON.stringify(draft), 'about', 'About', JSON.stringify(about), Date.now());
  // Never published.
  page.run(ulid(22), site, 'plans', 'SECRET plans', JSON.stringify(draft), null, null, null, null);
  conn.close();
}

function allFiles(dir: string, base = dir): string[] {
  return readdirSync(dir).flatMap((name) => {
    const p = join(dir, name);
    return statSync(p).isDirectory() ? allFiles(p, base) : [p.slice(base.length + 1)];
  });
}

test('gesso publish writes a static site with published content only', async ({ app, browser }) => {
  const work = mkdtempSync(join(tmpdir(), 'gesso-publish-e2e-'));
  try {
    const db = await createDatabase(join(work, 'data'));
    seed(db);
    const out = join(work, 'dist');
    execFileSync(BIN, ['publish', '--data-dir', join(work, 'data'), '--out', out, '--base-url', 'https://acme.test'], {
      stdio: 'pipe',
    });

    const files = allFiles(out).sort();
    expect(files).toEqual(['.gesso-publish.json', 'about/index.html', 'index.html', 'robots.txt', 'sitemap.xml']);
    for (const f of files) {
      const text = readFileSync(join(out, f), 'utf8');
      expect(text).not.toContain('SECRET');
      expect(text).not.toContain('<script');
    }
    expect(readFileSync(join(out, 'sitemap.xml'), 'utf8')).toContain('<loc>https://acme.test/about/</loc>');

    // Serve the output folder under the app origin.
    await browser.route('**/__published/**', async (route) => {
      const path = decodeURIComponent(new URL(route.request.url).pathname.replace(/^\/__published\/?/, ''));
      const rel = normalize(path.endsWith('/') || path === '' ? join(path, 'index.html') : path);
      const file = resolve(out, rel);
      if (!file.startsWith(out + sep) || !existsSync(file)) {
        await route.fulfill({ status: 404, body: 'not found' });
        return;
      }
      const type = file.endsWith('.html') ? 'text/html; charset=utf-8' : 'text/plain';
      await route.fulfill({ status: 200, body: readFileSync(file, 'utf8'), contentType: type });
    });

    await app.open('/__published/');
    await expect(browser.locator('h1')).toHaveText('Make something quiet.');
    await expect(browser.locator('h2')).toHaveText(['Alpha post', 'Beta post']);
    await expect(browser.locator('a[href="/start"]')).toHaveText('Get started');
    await expect(browser.locator('body')).not.toContainText('SECRET');
    expect(await browser.evaluate(() => document.scripts.length)).toBe(0);
    expect(await browser.evaluate(() => [...document.querySelectorAll('*')].some((el) => [...el.attributes].some((a) => a.name.startsWith('on'))))).toBe(false);

    await app.open('/__published/about/');
    await expect(browser.locator('p')).toHaveText('About Acme');
    expect(await browser.title()).toBe('About');
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
});
