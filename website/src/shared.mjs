// What all pages of the website share: the languages, the head, the bar at the top, the end, and the blocks that the pages are put together from.
import en from './words/en.mjs';
import es from './words/es.mjs';
import pt from './words/pt-BR.mjs';

/** The first one is what a reader gets whose language is not here. */
export const LANGUAGES = [en, pt, es];

export const link = (href, text, more = '') => `<a href="${href}"${more}>${text}</a>`;
/** A page of the docs, by its place in docs-site/content. */
export const docs = (site, page) => `${site.docs}/${page}/`;
export const rows = (list) => `<dl class="rows">
${list.map(([name, text]) => `        <div><dt>${name}</dt><dd>${text}</dd></div>`).join('\n')}
      </dl>`;
/** {Words} stay on one line as long as they fit on one. */
export const keep = (text) => text.replace(/\{(.*?)\}/g, '<span class="keep">$1</span>');
/** [Words] are a link to there. */
export const linked = (text, href) => text.replace(/\[(.*?)\]/, (all, words) => link(href, words));
/** A row whose words have a link in them. */
export const row = ([name, text], href) => [name, linked(text, href)];

/** The address of a page in a language: `address(t, 'pricing')`. Without a name it is the start page. */
export const address = (t, id = '') => t.path + id;

/** Where the page stands in each language, for search engines and for whoever changes it. */
const others = (site, id) => [...LANGUAGES.map((t) => [t.lang, address(t, id)]), ['x-default', address(LANGUAGES[0], id)]].map(([lang, path]) => `<link rel="alternate" hreflang="${lang}" href="${site.url}${path}">`).join('\n');

/** `id` is the name of the page, '' the start page. Without one it is the page for a wrong address, which search engines leave out. `script` is one that only this page has: src/<script>.ts. */
export function head({ site, t, title, description, id, hash, style, script }) {
  const path = id === undefined ? '' : address(t, id);
  return `<!doctype html>
<html lang="${t.lang}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>${title}</title>
${path ? `<meta name="description" content="${description}">
<link rel="canonical" href="${site.url}${path}">
${others(site, id)}
<meta property="og:type" content="website">
<meta property="og:site_name" content="Gesso">
<meta property="og:locale" content="${t.lang.replace('-', '_')}">
<meta property="og:title" content="${title}">
<meta property="og:description" content="${description}">
<meta property="og:url" content="${site.url}${path}">
<meta property="og:image" content="${site.url}/og.png">
<meta property="og:image:width" content="1200">
<meta property="og:image:height" content="630">
<meta property="og:image:alt" content="${t.card}">
<meta name="twitter:card" content="summary_large_image">` : '<meta name="robots" content="noindex">'}
<meta name="color-scheme" content="light dark">
<meta name="theme-color" content="#ffffff" media="(prefers-color-scheme: light)">
<meta name="theme-color" content="#141513" media="(prefers-color-scheme: dark)">
<link rel="icon" href="/favicon.ico" sizes="48x48">
<link rel="icon" href="/favicon.svg" type="image/svg+xml">
<link rel="apple-touch-icon" href="/apple-touch-icon.png">
<link rel="preload" href="/geist.woff2" as="font" type="font/woff2" crossorigin>
<style>${style}</style>
<script type="module" src="/${hash('page.js')}"></script>${script ? `\n<script type="module" src="/${hash(`${script}.js`)}"></script>` : ''}
</head>
<body>
<a class="skip" href="#content">${t.skip}</a>`;
}

const DOWN = '<svg class="down" viewBox="0 0 12 12" width="12" height="12" aria-hidden="true"><path d="M2.5 4.5 6 8l3.5-3.5"/></svg>';

/** The language of this page, which opens the list of all, each named in itself. Links, so it works without a script and search engines follow them. */
const languages = (t, id) => `<details class="languages">
    <summary><svg viewBox="0 0 20 20" width="18" height="18" aria-hidden="true"><circle cx="10" cy="10" r="7.25"/><path d="M2.75 10h14.5M10 2.75c4 4 4 10.5 0 14.5M10 2.75c-4 4-4 10.5 0 14.5"/></svg><span><span class="unseen">${t.languages}: </span>${t.name}</span>${DOWN}</summary>
    <ul>${LANGUAGES.map((one) => `<li>${link(address(one, id), one.name, ` lang="${one.lang}" hreflang="${one.lang}"${one === t ? ' aria-current="true"' : ''}`)}</li>`).join('')}</ul>
  </details>`;

/** All pages, by what they are for: the lists at the top and at the end. A page has the name and the line that it gives itself. */
const GROUPS = {
  product: ['features'],
  see: ['#examples', 'playground', 'benchmarks', 'security'],
  solutions: ['small-business', 'teams', 'agencies', 'franchise', 'enterprise', 'developers'],
  switching: ['migrate', 'compare/wordpress', 'compare/webflow', 'compare/payload', 'compare/directus'],
  resources: ['showcase', 'roadmap', 'changelog', 'github'],
};
/** What /features is about, each with the place where it stands there, and then the page itself. */
const features = ({ t, pages }) => {
  const { parts, all, line } = pages.find((one) => one.id === 'features').words[t.lang];
  return [...Object.entries(parts).map(([id, one]) => [`${address(t, 'features')}#${id}`, one.name, one.line]), [address(t, 'features'), all, line, 'features']];
};
/** The links of a group as [address, words, line below them, name of the page]. */
const inside = ({ site, t, pages }, group) => GROUPS[group].map((id) => {
  const own = { '#examples': [address(t, id), t.examples, t.lines.examples], developers: [docs(site, 'build'), ...t.developers], github: [site.repo, 'GitHub', t.lines.github] }[id];
  if (own) return own;
  const { name, line } = pages.find((one) => one.id === id).words[t.lang];
  return [address(t, id), id.startsWith('compare/') ? t.versus(name) : name, line, id];
});

export const top = (d) => {
  const { site, t, id, wordmark } = d;
  const to = ([href, text, line, place]) => link(href, line ? `<span>${text}<small>${line}</small></span>` : text, place && place === id ? ' aria-current="page"' : '');
  /** `where` is "top" on a desk, with a line below each name, and "menu" on a phone, where the names are enough. */
  const list = (group, where, more = '') => `<ul${more}>${(group === 'product' ? features(d) : inside(d, group)).map(([href, text, line, place]) => `<li>${to([href, text, where === 'top' && line, place])}</li>`).join('')}</ul>`;
  // On a desk an open list closes the one before it. In the menu of a phone they stay, so that nothing moves away under a finger.
  const fold = (where, group, second) => `<details class="fold${second ? ` two ${group}` : ''}"${where === 'top' ? ' name="top"' : ''}><summary>${t[group]}${DOWN}</summary><div class="list">${list(group, where)}${second ? `<div><p id="${where}-${second}">${t[second]}</p>${list(second, where, ` aria-labelledby="${where}-${second}"`)}</div>` : ''}</div></details>`;
  const links = (where) => `${fold(where, 'product', 'see')}${fold(where, 'solutions', 'switching')}${fold(where, 'resources')}${to([address(t, 'pricing'), t.pricing, '', 'pricing'])}${link(site.docs, t.docs)}`;
  return `<header class="top wrap">
  <a class="name" href="${t.path}" aria-label="${t.start}">${wordmark}</a>
  <nav class="wide" aria-label="${t.main}">${links('top')}</nav>
  ${languages(t, id)}
  <a class="button small" href="${t.path}#install">${site.install ? t.install : t.get}</a>
  <details class="narrow">
    <summary aria-label="${t.menu}"><svg viewBox="0 0 20 20" width="20" height="20" aria-hidden="true"><path d="M3 6h14M3 10h14M3 14h14"/></svg></summary>
    <nav aria-label="${t.main}">${links('menu')}${languages(t, id)}</nav>
  </details>
</header>`;
};

export const foot = (d) => {
  const { site, t, wordmark } = d;
  const more = { product: [...inside(d, 'see'), [address(t, 'pricing'), t.pricing]], resources: [[site.docs, t.docs], [`${site.repo}/blob/main/LICENSE`, t.license]] };
  return `<footer class="wrap">
  <a class="name" href="${t.path}" aria-label="${t.start}">${wordmark}</a>
  ${Object.keys(GROUPS).filter((group) => group !== 'see').map((group) => `<nav aria-labelledby="end-${group}"><h2 id="end-${group}">${t[group]}</h2>${[...inside(d, group), ...(more[group] ?? [])].map(([href, text]) => link(href, text)).join('')}</nav>`).join('\n  ')}
</footer>
</body>
</html>
`;
};

/** The first screen of a page below the start page. `buttons` are [address, words], the first one stands out. `[Words]` in the note lead to `there`. */
export const opening = ({ headline, lead, buttons = [], note, there }) => `<section class="opening wrap">
    <h1>${keep(headline)}</h1>
    <p>${lead}</p>
${buttons.length ? `    <p class="buttons">${buttons.map(([href, text], i) => link(href, text, ` class="button${i ? ' plain' : ''}"`)).join('')}</p>\n` : ''}${note ? `    <p class="note">${linked(note, there)}</p>\n` : ''}  </section>`;

/** A heading with its words on the left, and what belongs to it on the right. `more` is [address, words] of one link. */
export const part = ({ id, headline, lead, more, dark }, right) => {
  const inside = `<div>
      <h2>${keep(headline)}</h2>
${lead ? `      <p>${lead}</p>\n` : ''}${more ? `      ${link(...more, ' class="more"')}\n` : ''}    </div>
    <div>
      ${right}
    </div>`;
  return dark ? `<section class="dark"${id ? ` id="${id}"` : ''}><div class="wrap split">
    ${inside}
  </div></section>` : `<section class="wrap split"${id ? ` id="${id}"` : ''}>
    ${inside}
  </section>`;
};

/** The same with what belongs to it below, over the whole width: for wide tables, cards and pictures. */
export const broad = ({ id, headline, lead, more }, below) => `<section class="wrap"${id ? ` id="${id}"` : ''}>
    <div class="beside">
      <h2>${keep(headline)}</h2>
      ${lead || more ? `<div>${lead ? `<p>${lead}</p>` : ''}${more ? link(...more, ' class="more"') : ''}</div>` : ''}
    </div>
    ${below}
  </section>`;

/** A table that scrolls by itself where it is too wide. The first cell of each row is its name. `id` has to be the only one on the page. */
export const grid = ({ id, caption, columns }, list) => `<div class="scroll" role="region" aria-labelledby="${id}">
      <table>
        <caption id="${id}">${caption}</caption>
        <thead><tr>${columns.map((one) => `<th scope="col">${one}</th>`).join('')}</tr></thead>
        <tbody>
          ${list.map(([name, ...cells]) => `<tr><th scope="row">${name}</th>${cells.map((one) => `<td>${one}</td>`).join('')}</tr>`).join('\n          ')}
        </tbody>
      </table>
      </div>`;

/** Commands with a button that copies them. */
export const commands = (t, label, lines) => `<div class="code"><p><span>${label}</span><button type="button" class="button plain small" data-copied="${t.copied}" data-select="${t.select}" hidden>${t.copy}</button></p><pre role="region" aria-label="${t.commands}"><code>${lines.join('\n')}</code></pre></div>`;

/** Where a page ends: one sentence, and what to do next. */
export const next = ({ headline, lead, buttons }) => `<section class="wrap next">
    <h2>${keep(headline)}</h2>
${lead ? `    <p>${lead}</p>\n` : ''}    <p class="buttons">${buttons.map(([href, text], i) => link(href, text, ` class="button${i ? ' plain' : ''}"`)).join('')}</p>
  </section>`;

/** A page below the start page: one of src/pages. */
export const page = (one, { t = LANGUAGES[0], ...more }) => {
  const w = one.words[t.lang], d = { ...more, t, w, id: one.id };
  return `${head({ ...d, title: w.title, description: w.description, script: one.script })}
${top(d)}
<main id="content" class="below">
  ${one.main(d)}
</main>
${foot(d)}`;
};
