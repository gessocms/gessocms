#!/usr/bin/env node
// Writes the website to dist/: the page from src/, the pictures, the files of public/ and the brand
// files of assets/brand. Wrangler runs it before `dev` and `deploy`.
import { build } from 'esbuild';
import { createHash } from 'node:crypto';
import { copyFileSync, cpSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { wordmark } from '../../assets/brand/mark.mjs';
import { INK, still } from '../../editor/src/auth/brushShape.ts';
import { home, LANGUAGES, missing, plain as words } from '../src/page.mjs';

const at = (path) => fileURLToPath(new URL(`../${path}`, import.meta.url));
const read = (path) => JSON.parse(readFileSync(at(path), 'utf8'));
const site = read('data/site.json');
const out = at('dist/');
rmSync(out, { recursive: true, force: true });
mkdirSync(out + 'assets', { recursive: true });

// Styles and scripts carry a hash in their names and can stay in a cache for a year.
const named = {};
const { outputFiles } = await build({
  absWorkingDir: at('.'), entryPoints: ['src/page.ts', 'src/style.css'], bundle: true, minify: true, splitting: true, format: 'esm',
  target: ['chrome123', 'firefox120', 'safari17.5'], external: ['/geist.woff2'], outdir: out + 'assets', entryNames: '[name]-[hash]', chunkNames: '[name]-[hash]', write: false,
});
for (const file of outputFiles) {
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
  site, speed: read('data/speed.json'), examples: read('data/examples.json'), hash, picture,
  // In the colors of the page around them.
  wordmark: plain(wordmark('currentColor'), 'aria-hidden="true"').replace(/ role="img" aria-label="[^"]*"/, '').replace(/<title>.*?<\/title>/, ''),
  brush: plain(still(), '').replaceAll(`stroke="${INK}"`, 'stroke="currentColor"'),
};
for (const t of LANGUAGES) {
  mkdirSync(out + t.path, { recursive: true });
  writeFileSync(`${out}${t.path}index.html`, home({ ...data, t }));
  // Cloudflare sends the one that is nearest to the address.
  writeFileSync(`${out}${t.path}404.html`, missing({ ...data, t }));
}
writeFileSync(out + 'llms.txt', words(data));
writeFileSync(out + 'robots.txt', `User-agent: *\nAllow: /\n\nSitemap: ${site.url}/sitemap.xml\n`);
writeFileSync(out + 'sitemap.xml', `<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">${LANGUAGES.map(({ path }) => `<url><loc>${site.url}${path}</loc></url>`).join('')}</urlset>\n`);
cpSync(at('examples'), `${out}examples`, { recursive: true });
cpSync(at('public'), out, { recursive: true });
// Answers from the first deploy on, and says itself that there is no release. The page prints it once data/site.json names it.
copyFileSync(at('../install.sh'), out + 'install.sh');
copyFileSync(at('../assets/brand/icon.svg'), out + 'favicon.svg');
for (const name of ['favicon.ico', 'apple-touch-icon.png', 'og.png']) copyFileSync(at(`../assets/brand/${name}`), out + name);
console.log(`website/dist: ${Object.values(named).join(', ')}`);
