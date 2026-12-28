// Publish end to end: seed a database, run `gesso publish --out`, open the
// static output in the browser, and check it shows published content only.
//
// Needs the gesso binary (CI builds it with `cargo build -p gesso`).
// Override the path with GESSO_BIN.
import { test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { execFileSync, spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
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

function seed(db: string): { hash: string; png: Buffer } {
  const conn = new DatabaseSync(db);
  const site = ulid(1);
  const posts = ulid(2);
  conn.prepare("INSERT INTO sites (id, name, domain, settings_json, created_at) VALUES (?, 'Acme', 'acme.test', '{}', 1)").run(site);
  conn.prepare("INSERT INTO collections (id, site_id, name, slug) VALUES (?, ?, 'Posts', 'posts')").run(posts, site);
  conn
    .prepare("INSERT INTO fields (id, collection_id, name, key, type, required, position) VALUES (?, ?, 'Title', 'title', 'text', 1, 0)")
    .run(ulid(3), posts);
  const item = conn.prepare(
    `INSERT INTO items (id, collection_id, slug, data_json, created_at, updated_at,
       published_slug, published_data_json, published_seo_json, published_at, first_published_at)
     VALUES (?, ?, ?, ?, 1, 1, ?, ?, '{}', ?, ?)`,
  );
  const alpha = JSON.stringify({ title: 'Alpha post' });
  item.run(ulid(10), posts, 'alpha', JSON.stringify({ title: 'SECRET newer title' }), 'alpha', alpha, 1, 1);
  const beta = JSON.stringify({ title: 'Beta post' });
  item.run(ulid(11), posts, 'beta', beta, 'beta', beta, 1, 1);
  item.run(ulid(12), posts, 'secret', JSON.stringify({ title: 'SECRET draft post' }), null, null, null, null);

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

  // Stored shape: extras in seo.import.nodes (the publish snapshot used to drop these).
  const png = Buffer.from(
    'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==',
    'base64',
  );
  const hash = createHash('sha256').update(png).digest('hex');
  const src = `/media/${hash}.png`;
  const extrasTree = {
    id: 'root',
    kind: 'section',
    children: [
      { id: 'pic', kind: 'image', text: src },
      { id: 'lnk', kind: 'link', text: 'About link' },
      { id: 'btn', kind: 'button', text: 'Go' },
      { id: 'h', kind: 'heading', text: 'Deep' },
    ],
  };
  const extrasSeo = {
    import: {
      nodes: {
        pic: { src, alt: 'AI logo' },
        lnk: { href: '/about/' },
        btn: { href: '/about/' },
        h: { level: 2 },
      },
    },
  };
  const extrasPage = conn.prepare(
    `INSERT INTO pages (id, site_id, slug, title, tree_json, seo_json, updated_at,
       published_slug, published_title, published_tree_json, published_seo_json, published_at)
     VALUES (?, ?, ?, ?, ?, ?, 1, ?, ?, ?, ?, ?)`,
  );
  extrasPage.run(
    ulid(23),
    site,
    'ai-media',
    'AI Media',
    JSON.stringify(extrasTree),
    JSON.stringify(extrasSeo),
    'ai-media',
    'AI Media',
    JSON.stringify(extrasTree),
    JSON.stringify(extrasSeo),
    Date.now(),
  );
  conn
    .prepare(
      "INSERT INTO media (id, kind, mime, ext, bytes, width, height, original_name, alt, created_at) VALUES (?, 'image', 'image/png', 'png', ?, 1, 1, 'logo.png', 'library alt', 1)",
    )
    .run(hash, png.length);
  conn.close();
  return { hash, png };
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
    const dataDir = join(work, 'data');
    const db = await createDatabase(dataDir);
    const { hash, png } = seed(db);
    const mediaDir = join(dataDir, 'media', hash.slice(0, 2));
    mkdirSync(mediaDir, { recursive: true });
    writeFileSync(join(mediaDir, `${hash}.png`), png);
    const out = join(work, 'dist');
    execFileSync(BIN, ['publish', '--data-dir', dataDir, '--out', out, '--base-url', 'https://acme.test'], {
      stdio: 'pipe',
    });

    const files = allFiles(out).sort();
    expect(files).toEqual([
      '.gesso-form.json',
      '.gesso-publish.json',
      '.gesso-site.json',
      '404.html',
      '404.html.br',
      '404.html.gz',
      '_headers',
      'about/index.html',
      'about/index.html.br',
      'about/index.html.gz',
      'ai-media/index.html',
      'ai-media/index.html.br',
      'ai-media/index.html.gz',
      'index.html',
      'index.html.br',
      'index.html.gz',
      `media/${hash}.png`,
      'robots.txt',
      'sitemap.xml',
    ]);
    const notFound = readFileSync(join(out, '404.html'), 'utf8');
    expect(notFound).toContain('Page not found');
    expect(notFound).not.toContain('<script');
    const extrasHtml = readFileSync(join(out, 'ai-media/index.html'), 'utf8');
    expect(extrasHtml).toContain(`src="/media/${hash}.png"`);
    expect(extrasHtml).toMatch(/alt="(AI logo|library alt)"/);
    expect(extrasHtml).toContain('href="/about/"');
    expect(extrasHtml).toContain('<h2>Deep</h2>');
    expect(extrasHtml).not.toContain('<h1>Deep</h1>');
    expect(extrasHtml).toContain('About link');
    for (const f of files) {
      if (f.endsWith('.png')) continue;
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
    await expect(browser.locator('h2')).toHaveText(['Beta post', 'Alpha post']);
    await expect(browser.locator('a[href="/start"]')).toHaveText('Get started');
    await expect(browser.locator('body')).not.toContainText('SECRET');
    expect(await browser.evaluate(() => document.scripts.length)).toBe(0);
    expect(await browser.evaluate(() => [...document.querySelectorAll('*')].some((el) => [...el.attributes].some((a) => a.name.startsWith('on'))))).toBe(false);

    await app.open('/__published/about/');
    await expect(browser.locator('p')).toHaveText('About Acme');
    expect(await browser.title()).toBe('About');

    await app.open('/__published/ai-media/');
    await expect(browser.locator('img')).toHaveAttribute('src', `/media/${hash}.png`);
    await expect(browser.locator('img')).toHaveAttribute('alt', /AI logo|library alt/);
    await expect(browser.locator('a[href="/about/"]').first()).toHaveText('About link');
    await expect(browser.locator('h2')).toHaveText('Deep');

    const port = 18000 + Math.floor(Math.random() * 2000);
    const server = spawn(BIN, ['--data-dir', dataDir, '--addr', `127.0.0.1:${port}`], { stdio: 'ignore' });
    try {
      let up = false;
      for (let i = 0; i < 300; i++) {
        try {
          const h = await fetch(`http://127.0.0.1:${port}/healthz`);
          if (h.ok) {
            up = true;
            break;
          }
        } catch {
          // not listening yet
        }
        await new Promise((r) => setTimeout(r, 100));
      }
      expect(up).toBe(true);
      const rest = await fetch(`http://127.0.0.1:${port}/api/v1/pages/ai-media`);
      expect(rest.ok).toBe(true);
      const restBody = (await rest.json()) as { data: { tree: unknown } };
      const restTree = JSON.stringify(restBody.data.tree);
      expect(restTree).toContain('/media/');
      expect(restTree).toContain('AI logo');
      expect(restTree).toContain('/about/');
      expect(restTree).toContain('"level":2');
      const gql = await fetch(`http://127.0.0.1:${port}/graphql`, {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ query: '{ page(slug: "ai-media") { tree } }' }),
      });
      expect(gql.ok).toBe(true);
      const gqlBody = (await gql.json()) as { data: { page: { tree: unknown } } };
      const gqlTree = JSON.stringify(gqlBody.data.page.tree);
      expect(gqlTree).toContain('AI logo');
      expect(gqlTree).toContain('/about/');
      expect(gqlTree).toContain('"level":2');
    } finally {
      server.kill('SIGTERM');
      await new Promise((r) => server.once('exit', r));
    }
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
});
