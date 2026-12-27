// The words and the structure of the website. scripts/build.mjs fills in the data and writes the files.

/** The systems of bench/, in the order of the tables. `api` marks those without a website of their own. */
export const SYSTEMS = [
  ['gesso', 'Gesso'],
  ['wordpress-cache', 'WordPress with a cache'],
  ['wordpress', 'WordPress'],
  ['wordpress-mariadb', 'WordPress with MariaDB'],
  ['ghost', 'Ghost'],
  ['emdash', 'EmDash'],
  ['astro', 'Astro with nginx'],
  ['payload', 'Payload', 'api'],
  ['strapi', 'Strapi', 'api'],
  ['directus', 'Directus', 'api'],
];

const link = (href, text, more = '') => `<a href="${href}"${more}>${text}</a>`;
/** A page of the docs, by its place in docs-site/content. */
const docs = (site, page) => `${site.docs}/${page}/`;
const rows = (list) => `<dl class="rows">
${list.map(([name, text]) => `        <div><dt>${name}</dt><dd>${text}</dd></div>`).join('\n')}
      </dl>`;
/** Words that stay on one line as long as they fit on one. */
const keep = (text) => `<span class="keep">${text}</span>`;

function head({ site, title, description, path, hash }) {
  return `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>${title}</title>
${path ? `<meta name="description" content="${description}">
<link rel="canonical" href="${site.url}${path}">
<meta property="og:type" content="website">
<meta property="og:site_name" content="Gesso">
<meta property="og:title" content="${title}">
<meta property="og:description" content="${description}">
<meta property="og:url" content="${site.url}${path}">
<meta property="og:image" content="${site.url}/og.png">
<meta property="og:image:width" content="1200">
<meta property="og:image:height" content="630">
<meta property="og:image:alt" content="Click your website. Change it. Beside it a paint brush with its tip in an orange dot.">
<meta name="twitter:card" content="summary_large_image">` : '<meta name="robots" content="noindex">'}
<meta name="color-scheme" content="light dark">
<meta name="theme-color" content="#ffffff" media="(prefers-color-scheme: light)">
<meta name="theme-color" content="#141513" media="(prefers-color-scheme: dark)">
<link rel="icon" href="/favicon.ico" sizes="48x48">
<link rel="icon" href="/favicon.svg" type="image/svg+xml">
<link rel="apple-touch-icon" href="/apple-touch-icon.png">
<link rel="preload" href="/geist.woff2" as="font" type="font/woff2" crossorigin>
<link rel="stylesheet" href="/${hash('style.css')}">
<script type="module" src="/${hash('page.js')}"></script>
</head>
<body>
<a class="skip" href="#content">Skip to content</a>`;
}

const top = ({ site, speed, wordmark }) => {
  const links = [['/#what', 'What it does'], ...(speed.place ? [['/#speed', 'Speed']] : []), [site.docs, 'Docs'], [site.repo, 'GitHub']].map(([href, text]) => link(href, text));
  return `<header class="top wrap">
  <a class="name" href="/" aria-label="Gesso, start page">${wordmark}</a>
  <nav class="wide" aria-label="Main">${links.join('')}</nav>
  <a class="button small" href="/#install">${site.install ? 'Install' : 'Get Gesso'}</a>
  <details class="narrow">
    <summary aria-label="Menu"><svg viewBox="0 0 20 20" width="20" height="20" aria-hidden="true"><path d="M3 6h14M3 10h14M3 14h14"/></svg></summary>
    <nav aria-label="Main">${links.join('')}</nav>
  </details>
</header>`;
};

const foot = ({ site, wordmark }) => `<footer class="wrap">
  <a class="name" href="/" aria-label="Gesso, start page">${wordmark}</a>
  <nav aria-label="More">${[
    [site.docs, 'Docs'], [site.repo, 'GitHub'], [`${site.repo}/blob/main/SECURITY.md`, 'Security'], [`${site.repo}/blob/main/LICENSE`, 'License'],
  ].map(([href, text]) => link(href, text)).join('')}</nav>
</footer>
</body>
</html>
`;

function hero({ site, brush, picture }) {
  return `<section class="hero wrap">
    <div class="lead">
      <h1>Click your website. ${keep('Change it.')}</h1>
      <p>Gesso is a free, open-source program for making and running your website. You edit the page itself.</p>
      <p class="buttons"><a class="button" href="#install">${site.install ? 'Install Gesso' : 'Build from source'}</a>${site.demo ? link(site.demo, 'Try the demo', ' class="button plain"') : link(site.docs, 'Read the docs', ' class="button plain"')}</p>${site.install ? '' : `
      <p class="note">No release yet. The first one is coming.</p>`}
    </div>
    <div class="brush" aria-hidden="true">${brush}</div>
    <figure>
      ${picture('edit', 'The Gesso editor with the page of a flower shop. The price of ten roses is selected and now says 15 euros. Above the page it says that changes are not published.', { phone: 'phone-top', tablet: 'tablet', eager: true, sizes: '(min-width: 1240px) 1144px, 94vw' })}
      <figcaption>Rosa raises a price. Her visitors still see the old one until she publishes.</figcaption>
    </figure>
  </section>`;
}

function apps({ site, picture }) {
  const connect = link(docs(site, 'write/claude'), 'How to connect an app', ' class="more"');
  const never = 'Messages from your visitors, passwords, or the accounts of your team.';
  const key = 'an access key from an AI provider such as OpenAI or Anthropic';
  if (site.suggestions) {
    return `<section class="wrap" id="what">
    <div class="beside">
      <h2>${keep('Ask Claude or ChatGPT.')} ${keep('You have the last word.')}</h2>
      <div><p>Connect the AI app you already use. You see each suggestion before and after, and nothing changes on your site until you keep it.</p>${connect}</div>
    </div>
    <figure>
      ${picture('review', 'A suggestion from Claude in Gesso: roses from 12 to 15 euros on two pages. Each page shows the text now and with the suggestion, with the buttons Discard and Keep.', { phone: 'phone-review', tablet: 'tablet-review', sizes: '(min-width: 1240px) 1144px, 94vw' })}
      <figcaption>For this picture a script played the part of Claude. The screen is the real one.</figcaption>
    </figure>
      ${rows([
        ['What it never gets', never],
        ['Without an app', `You can also ask in the editor, with ${key}.`],
        ...(site.appsTried ? [] : [['Not tried yet', 'Gesso speaks MCP, the protocol of these apps. So far we have tested it with programs that stand in for them, not with Claude or ChatGPT themselves.']]),
      ])}
  </section>`;
  }
  return `<section class="wrap split" id="what">
    <div>
      <h2>${keep('Let AI draft it.')} ${keep('You have the last word.')}</h2>
      <p>Describe a change in the editor. The AI drafts it on the page, and you keep it or undo it.</p>
      ${link(docs(site, 'write/ai-help'), 'How it works', ' class="more"')}
    </div>
      ${rows([
        ['What you need', `${key[0].toUpperCase()}${key.slice(1)}. The provider charges you for what you use.`],
        ['What it never gets', never],
        ['Claude and ChatGPT', `Connect the app you already use. Today it can read your menu and the list of your pages. Suggesting changes comes next. ${link(docs(site, 'write/claude'), 'How to connect an app')}`],
      ])}
  </section>`;
}

const cards = ({ picture }) => `<section class="wrap cards">
    <div class="card orange">
      <div><h2>Fix it ${keep('from the bus')}</h2><p>The same editor works on your phone. Tap a text, change it, publish.</p></div>
      <div class="phone">${picture('phone', 'The Gesso editor on a phone. The price of ten roses is selected, with the buttons Add another price and Done below the page.', { sizes: '300px' })}</div>
    </div>
    <div class="card grey">
      <div><h2>Know what ${keep('goes live')}</h2><p>A small change goes live at once. If a page is new, a colleague changed something or a picture has no description, Gesso shows you first.</p></div>
      <div class="panel">${picture('publish', 'The panel before publishing. It names the address of the new page, says that changes by Ana go online too, and asks for the description of a picture.', { phone: 'phone-publish', phoneSizes: '(min-width: 520px) 460px, calc(100vw - 60px)', sizes: '460px' })}</div>
    </div>
  </section>`;

const moving = ({ site }) => `<section class="wrap split" id="moving">
    <div>
      <h2>Bring your old site ${keep('with you')}</h2>
      <p>From WordPress, Ghost, Webflow, Hugo, a spreadsheet or a feed. See what will be moved before anything happens. If you don’t like the result, undo the whole import.</p>${site.movesTried ? '' : `
      <p>So far we have tried this with example sites that we wrote ourselves.</p>`}
      <p>No site yet? Start from a finished one for a local shop, a restaurant, a blog or a portfolio.</p>
      ${link(docs(site, 'run/import'), 'How moving works', ' class="more"')}
    </div>
      ${rows([
        ['Posts and pages', 'With their dates, categories and tags, and with the writers that the export names.'],
        ['Page builders', 'Pages made in WordPress with Gutenberg, Elementor, Divi, WPBakery or Bricks become sections that you can edit. Gesso lists what it has no counterpart for.'],
        ['Pictures and files', 'Fetched from the old site, with their descriptions.'],
        ['Your old addresses', 'If the export names them, old links lead to the new pages. Gesso lists those that cannot.'],
        ['Your menu', 'Taken over if it is in the export. Otherwise Gesso makes one from your pages.'],
        ['Forms', 'Those of Contact Form 7, WPForms, Gravity Forms and three page builders come along. You make others again. Old messages stay behind.'],
        ['Comments and plugins', 'Stay behind. Gesso names what it finds before you start.'],
      ])}
  </section>`;

const num = (value) => value.toLocaleString('en-US', { maximumFractionDigits: value < 10 ? 1 : 0 });
const time = (ms) => (Math.round(ms) < 1000 ? `${num(Math.round(ms))} ms` : `${num(ms / 1000)} s`);

function speed({ site, speed: { place, systems } }) {
  const more = (text) => link(`${site.repo}/tree/main/bench`, text, ' class="more"');
  const section = (left, right) => `<section class="dark" id="speed">
    <div class="wrap split">
    <div>
      <h2>Check our speed yourself</h2>
      ${left}
    </div>
    <div>
      ${right}
    </div>
    </div>
  </section>`;
  if (!place) {
    return section(`<p>We ran a first comparison on 26 December 2026, on a laptop and not with the program that we will release. So there is no number here yet. The results and the scripts are public.</p>
      ${more('Look at the scripts')}`, rows([
      ['Where others did better', 'WordPress with a cache and the plain files of Astro sent more pages in a second. EmDash, Ghost and WordPress had a change on the website sooner, and all five others with a content API had it there sooner.'],
      ['Where Gesso did better', 'It gave more answers from the content API in a second, and used less memory than every other system with an editor in the browser.'],
      ['Against what', 'WordPress, Ghost, EmDash, Astro, Payload, Strapi and Directus, all with the same content on the same computer.'],
      ['The results', link(`${site.repo}/blob/main/docs/benchmarks/README.md`, 'All numbers, and what they do not say')],
      ['The rule', 'A table appears here when the released program was measured, with all systems or none. If one is faster than Gesso, you will read it here.'],
    ]));
  }
  /** One table: the name of each system, its time for a change, its memory. */
  const table = (id, caption, column, key, list) => `<div class="scroll" role="region" aria-labelledby="${id}">
      <table>
        <caption id="${id}">${caption}</caption>
        <thead><tr><th scope="col">System</th><th scope="col">${column}</th><th scope="col">Memory when idle</th></tr></thead>
        <tbody>
          ${list.map(([id, name]) => {
            const found = systems.find((one) => one.system === id);
            return `<tr><th scope="row">${id === 'gesso' ? 'Gesso<b class="dot">.</b>' : name} <small>${found.version}</small></th><td>${time(found[key])}</td><td>${num(found.memoryMB)} MB</td></tr>`;
          }).join('\n          ')}
        </tbody>
      </table>
      </div>`;
  return section(`<p>Every system ran on the same computer with the same content. The scripts are public.</p>
      ${more('Run the test yourself')}`, `<p class="note">${place.date}. ${place.machine}, of which each system may use 2 cores and 2 GB. ${place.posts} posts. Each number is the middle one of several rounds.</p>
      ${table('speed-website', 'Systems with a website', 'A change is live after', 'websiteMs', SYSTEMS.filter(([, , api]) => !api))}
      <p class="note">Astro only turns files into a website, and nobody can edit it in a browser. It is there to show what plain files need, not as a rival.</p>
      ${table('speed-api', 'Systems with only an API', 'A change is in the API after', 'apiMs', SYSTEMS.filter(([id, , api]) => api || id === 'gesso'))}
      <p class="note">These have no website of their own, so here Gesso is measured by its API too.</p>`);
}

function install({ site }) {
  const [label, lines, note] = site.install
    ? ['Linux and macOS', [`curl -fsSL ${site.install} | sh`, '~/.local/bin/gesso'], `Then open localhost:4848, create your account and name your site. The docs have the way for ${link(docs(site, 'run/install'), 'Windows and Docker')}.`]
    : ['Build from source', [`git clone ${site.repo}`, 'cd gessocms', '(cd editor &amp;&amp; npm ci &amp;&amp; npm run build)', 'cargo build --release --locked -p gesso', './target/release/gesso'],
      `You need Rust, Node 24 and more than 8 GB of memory for the last step. Then open localhost:4848, create your account and name your site. ${link(docs(site, 'run/install'), 'More about installing, also with less memory')}`];
  return `<section class="wrap split" id="install">
    <div>
      <h2>One program. One folder. Yours.</h2>
      <p>Run it on your computer or on a small server. Your pages are plain files that any web host can serve. Only forms and the count of visits need a running Gesso. Your content is in one folder, and one command backs it up.</p>
      <p>Free under AGPL-3.0, also for your business.</p>
    </div>
    <div>${site.install ? '' : `
      <p class="ahead">There is no release to install yet. The first one is coming, and until then you build Gesso yourself. If you would rather wait, open ${link(site.repo, 'Gesso on GitHub')}, choose Watch, Custom and Releases, and GitHub tells you when it is out.</p>`}
      <div class="code"><p><span>${label}</span><button type="button" class="button plain small" data-copy hidden>Copy</button></p><pre role="region" aria-label="Commands"><code>${lines.join('\n')}</code></pre></div>
      <p class="note">${note}</p>
      <p class="unseen" role="status"></p>
      ${rows([
        ['For a team', 'Five roles, from owner to viewer, and roles of your own, such as one for a single branch. If you like, a second person has to approve what goes live.'],
        ['In several languages', 'Pages, posts, the menu and forms are translated beside their originals. The editor itself speaks English, Portuguese and Spanish. No native speaker has read the last two yet.'],
        ['For many locations', `One website with a page for each shop, or a website for each that follows one brand. A change reaches all of them, or only some. ${link(docs(site, 'run/locations'), 'How locations work')}`],
        ['For developers', `Your published content over REST and GraphQL. With a key, programs can also write and publish. ${link(docs(site, 'build/content-api'), 'The API')}`],
      ])}
    </div>
  </section>`;
}

export const home = (d) => `${head({
  ...d, path: '/', title: 'Gesso. Click your website. Change it.',
  description: 'Gesso is a free, open-source program for making and running your website. You edit the page itself, and your visitors get plain files from your own server.',
})}
${top(d)}
<main id="content">
  ${hero(d)}
  ${apps(d)}
  ${cards(d)}
  ${moving(d)}
  ${speed(d)}
  ${install(d)}
</main>
${foot(d)}`;

export const missing = (d) => `${head({ ...d, title: 'This page does not exist. Gesso.' })}
${top(d)}
<main id="content" class="missing wrap">
  <div class="lead">
    <h1>There is nothing here.</h1>
    <p>The address may have a mistake in it, or the page is gone.</p>
    <p class="buttons"><a class="button" href="/">To the start page</a></p>
  </div>
  <div class="brush" aria-hidden="true">${d.brush}</div>
</main>
${foot(d)}`;

/** For programs that read websites instead of looking at them. */
export const plain = ({ site }) => `# Gesso

> Gesso (GessoCMS) is a free, open-source CMS. People edit the page itself, and it publishes plain HTML files. It is one program with one folder of data, written in Rust, under AGPL-3.0.

${site.install ? '' : 'There is no release yet. Until then it is built from source.\n\n'}- [Docs](${site.docs}): how to install, write, publish and move from another system
- [Install](${docs(site, 'run/install')})
- [Moving from WordPress, Ghost, Webflow, files or a feed](${docs(site, 'run/import')})
- [Connecting AI apps](${docs(site, 'write/claude')})
- [API](${docs(site, 'build/content-api')})
- [Source](${site.repo})
`;
