#!/usr/bin/env node
// Writes the website to dist/: the pages from src/, the pictures, the files of public/ and the brand
// files of assets/brand. Wrangler runs it before `dev` and `deploy`.
import { build } from 'esbuild';
import { createHash } from 'node:crypto';
import { copyFileSync, cpSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { wordmark } from '../../assets/brand/mark.mjs';
import { INK, still } from '../../editor/src/auth/brushShape.ts';
import { home, LANGUAGES, missing, plain as words } from '../src/page.mjs';
import { PAGES } from '../src/pages/index.mjs';
import { address, page } from '../src/shared.mjs';

const at = (path) => fileURLToPath(new URL(`../${path}`, import.meta.url));
const read = (path) => JSON.parse(readFileSync(at(path), 'utf8'));
const site = read('data/site.json');
const out = at('dist/');
rmSync(out, { recursive: true, force: true });
mkdirSync(out + 'assets', { recursive: true });

// Scripts carry a hash in their names and can stay in a cache for a year. The styles stand in the page,
// so that a phone draws it without asking a second time.
const named = {};
let style = '';
const { outputFiles } = await build({
  absWorkingDir: at('.'), entryPoints: ['src/page.ts', ...PAGES.flatMap(({ script }) => script ? [`src/${script}.ts`] : []), 'src/style.css'], bundle: true, minify: true, splitting: true, format: 'esm',
  target: ['chrome123', 'firefox120', 'safari17.5'], external: ['/geist.woff2'], outdir: out + 'assets', entryNames: '[name]-[hash]', chunkNames: '[name]-[hash]', write: false,
});
for (const file of outputFiles) {
  if (file.path.endsWith('.css')) {
    style = file.text.trim();
    continue;
  }
  writeFileSync(file.path, file.contents);
  const name = file.path.slice(out.length);
  named[name.replace(/^assets\/(\w+)-\w+/, '$1')] = name;
}
const hash = (name) => {
  if (!named[name]) throw new Error(`${name} was not built`);
  return named[name];
};

/** Width and height of a WebP file as pictures.mjs writes it. */
function size(name) {
  const file = readFileSync(at(`pictures/${name}.webp`));
  const kind = file.toString('latin1', 12, 16);
  if (kind === 'VP8X') return [file.readUIntLE(24, 3) + 1, file.readUIntLE(27, 3) + 1];
  if (kind === 'VP8 ') return [file.readUInt16LE(26) & 0x3fff, file.readUInt16LE(28) & 0x3fff];
  throw new Error(`${name}.webp is not a picture of pictures.mjs`);
}
const stamp = (name) => {
  const file = readFileSync(at(`pictures/${name}.webp`));
  const to = `assets/${name}-${createHash('sha256').update(file).digest('hex').slice(0, 8)}.webp`;
  writeFileSync(out + to, file);
  return `/${to}`;
};
/** A picture in the look of the reader's device, in two sizes. Where the screen is too narrow to read it there is one of a phone or a tablet. */
function picture(name, alt, { phone, phoneSizes = '92vw', tablet, sizes, eager, plain }) {
  const files = (id) => `${stamp(`${id}-small`)} ${size(`${id}-small`)[0]}w, ${stamp(id)} ${size(id)[0]}w`;
  // What looks the same by day and by night, such as an example site, is there once.
  if (plain) {
    const [width, height] = size(`${name}-small`);
    return `<img src="${stamp(`${name}-small`)}" srcset="${files(name)}" sizes="${sizes}" width="${width}" height="${height}" alt="${alt}" loading="lazy" decoding="async">`;
  }
  const [width, height] = size(`${name}-light-small`);
  const source = (id, media, wide) => {
    const [w, h] = size(`${id}-small`);
    return `<source media="${media}" srcset="${files(id)}" sizes="${wide}" width="${w}" height="${h}">`;
  };
  const dark = '(prefers-color-scheme: dark)';
  const upTo = (id, width, wide) => id ? source(`${id}-dark`, `(max-width: ${width}px) and ${dark}`, wide) + source(`${id}-light`, `(max-width: ${width}px)`, wide) : '';
  return `<picture>${upTo(phone, 640, phoneSizes)}${upTo(tablet, 1100, '94vw')}${source(`${name}-dark`, dark, sizes)}<img src="${stamp(`${name}-light-small`)}" srcset="${files(`${name}-light`)}" sizes="${sizes}" width="${width}" height="${height}" alt="${alt}"${eager ? ' fetchpriority="high"' : ' loading="lazy" decoding="async"'}></picture>`;
}

const plain = (svg, more) => svg.replace(/\n\s*/g, '').replace('<svg ', `<svg ${more} `);
const data = {
  site, speed: read('data/speed.json'), comparison: read('data/comparison.json'), examples: read('data/examples.json'), pages: PAGES, hash, style, picture,
  // In the colors of the page around them.
  wordmark: plain(wordmark('currentColor'), 'aria-hidden="true"').replace(/ role="img" aria-label="[^"]*"/, '').replace(/<title>.*?<\/title>/, ''),
  brush: plain(still(), '').replaceAll(`stroke="${INK}"`, 'stroke="currentColor"'),
};
for (const t of LANGUAGES) {
  mkdirSync(out + t.path, { recursive: true });
  writeFileSync(`${out}${t.path}index.html`, home({ ...data, t }));
  // Without a slash at the end of its address, as `/pricing`.
  for (const one of PAGES) {
    const to = `${out}${address(t, one.id)}.html`;
    mkdirSync(dirname(to), { recursive: true });
    writeFileSync(to, page(one, { ...data, t }));
  }
  // Cloudflare sends the one that is nearest to the address.
  writeFileSync(`${out}${t.path}404.html`, missing({ ...data, t }));
}
// The pages of the docs, for programs: the title and the description that stand on top of each.
const guides = ['write', 'run', 'build'].map((part) => {
  const folder = at(`../docs-site/content/${part}/`);
  const top = (file) => {
    const text = readFileSync(folder + file, 'utf8').split('+++')[1];
    const value = (key) => new RegExp(`^${key} = "(.*)"$`, 'm').exec(text)?.[1];
    return { id: `${part}/${file.slice(0, -3)}`, title: value('title'), about: value('description'), weight: Number(/^weight = (\d+)$/m.exec(text)?.[1]) };
  };
  return { ...top('_index.md'), pages: readdirSync(folder).filter((file) => file.endsWith('.md') && file !== '_index.md').map(top).sort((a, b) => a.weight - b.weight) };
});
writeFileSync(out + 'llms.txt', words({ ...data, guides }));
writeFileSync(out + 'robots.txt', `User-agent: *\nAllow: /\n\nSitemap: ${site.url}/sitemap.xml\n`);
writeFileSync(out + 'sitemap.xml', `<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">${['', ...PAGES.map(({ id }) => id)].flatMap((id) => LANGUAGES.map((t) => `<url><loc>${site.url}${address(t, id)}</loc></url>`)).join('')}</urlset>\n`);
cpSync(at('public'), out, { recursive: true });

// The policy names each style by its hash, so nothing else that stands in a page is obeyed. An example has
// styles of its own, and a wrong address in it gets the page of this website for that.
const own = (text) => `'sha256-${createHash('sha256').update(text).digest('base64')}'`;
const headers = readFileSync(at('public/_headers'), 'utf8');
const [line, before, after] = /^ *(Content-Security-Policy: .*style-src )'self'(.*)$/m.exec(headers);
const policy = (styles) => `  ${before}${[...new Set(styles)].map(own).join(' ')}${after}`;
let rules = headers.replace(line, policy([style]));
for (const { id } of data.examples) {
  const styles = [style];
  for (const file of readdirSync(at(`examples/${id}`), { recursive: true })) {
    if (file.endsWith('.css')) continue;
    const to = `${out}examples/${id}/${file}`;
    if (!file.endsWith('.html')) {
      cpSync(at(`examples/${id}/${file}`), to, { recursive: true, filter: (path) => !/\.(?:css|html)$/.test(path) });
      continue;
    }
    mkdirSync(dirname(to), { recursive: true });
    writeFileSync(to, readFileSync(at(`examples/${id}/${file}`), 'utf8').replace(/<link rel="stylesheet" href="\/([^"]+)">/g, (all, path) => {
      const text = readFileSync(at(path), 'utf8').trim();
      styles.push(text);
      return `<style>${text}</style>`;
    }));
  }
  rules += `\n/examples/${id}/*\n  ! Content-Security-Policy\n${policy(styles)}\n`;
}
// Cloudflare refuses a longer line.
for (const one of rules.split('\n')) if (one.length > 2000) throw new Error(`_headers: a line of ${one.length} characters`);
writeFileSync(out + '_headers', rules);
// Answers from the first deploy on, and says itself that there is no release. The page prints it once data/site.json names it.
copyFileSync(at('../install.sh'), out + 'install.sh');
copyFileSync(at('../assets/brand/icon.svg'), out + 'favicon.svg');
for (const name of ['favicon.ico', 'apple-touch-icon.png', 'og.png']) copyFileSync(at(`../assets/brand/${name}`), out + name);
console.log(`website/dist: ${Object.values(named).join(', ')}`);
