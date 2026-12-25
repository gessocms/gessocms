// The words and the structure of the website. scripts/build.mjs fills in the data and writes the files.

/** The systems of bench/, in the order of the table. `api` marks those without a website of their own. */
export const SYSTEMS = [
  ['gesso', 'Gesso'],
  ['wordpress-cache', 'WordPress with a cache'],
  ['wordpress', 'WordPress'],
  ['ghost', 'Ghost'],
  ['emdash', 'EmDash'],
  ['static', 'Zola, files only'],
  ['payload', 'Payload', 'api'],
  ['strapi', 'Strapi', 'api'],
  ['directus', 'Directus', 'api'],
];

const link = (href, text, more = '') => `<a href="${href}"${more}>${text}</a>`;
const rows = (list) => `<dl class="rows">
${list.map(([name, text, state]) => `        <div><dt>${name}${state ? ` <span class="state">${state}</span>` : ''}</dt><dd>${text}</dd></div>`).join('\n')}
      </dl>`;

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
<a class="skip" href="#content">Skip to the text</a>`;
}

const top = ({ site, wordmark }) => {
  const links = [['/#what', 'What it does'], ['/#speed', 'Speed'], [site.docs, 'Docs'], [site.repo, 'GitHub']].map(([href, text]) => link(href, text));
  return `<header class="top wrap">
  <a class="name" href="/" aria-label="Gesso, start page">${wordmark}</a>
  <nav class="wide" aria-label="Main">${links.join('')}</nav>
  <a class="button small" href="/#install">Install</a>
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
      <h1>Click your website. Change&nbsp;it.</h1>
      <p>Gesso is a free, open-source CMS. You edit the page itself, and your visitors get plain files from your own server.</p>
      <p class="buttons"><a class="button" href="#install">Install Gesso</a>${site.demo ? link(site.demo, 'Try the demo', ' class="button plain"') : link(site.docs, 'Read the docs', ' class="button plain"')}</p>
    </div>
    <div class="brush" aria-hidden="true">${brush}</div>
    <figure id="what">
      ${picture('edit', 'The Gesso editor with the page of a flower shop. The price of ten roses is selected and now says 15 euros. Above the page it says: Live. Changes not published.', { phone: 'phone-top', eager: true, sizes: '(min-width: 1240px) 1144px, 94vw' })}
      <figcaption>Rosa raises a price. Her visitors still see the old one until she publishes.</figcaption>
    </figure>
  </section>`;
}

function apps({ site, picture }) {
  const title = '<h2>Ask Claude or ChatGPT. You have the last&nbsp;word.</h2>';
  if (site.suggestions) {
    return `<section class="wrap" id="ai">
    <div class="beside">${title}<p>Connect the AI app you already use. It suggests, you see before and after, and nothing changes on your site until you keep it.</p></div>
    <figure>
      ${picture('review', 'A suggestion from Claude in Gesso: roses from 12 to 15 euros on two pages. Each page shows the text now and with the suggestion, with the buttons Discard and Keep.', { phone: 'phone-review', sizes: '(min-width: 1240px) 1144px, 94vw' })}
    </figure>
  </section>`;
  }
  return `<section class="wrap split" id="ai">
    <div>
      ${title}
      <p>Connect the AI app you already use. Today it can look at your site. Letting it suggest changes is in work.</p>
      ${link(`${site.docs}/ai-apps/`, 'How to connect an app', ' class="more"')}
    </div>
      ${rows([
        ['It looks', 'It reads the name of your site, its menu, its pages and what kinds of content it has.', 'Works today'],
        ['It suggests', 'You see before and after. Nothing changes until you keep it.', 'In work'],
        ['It never gets', 'Messages from your visitors, passwords, or the people in your team.'],
        ['With a key of your own', 'Describe a change in the editor. The AI drafts it on the page, and you keep it or undo it.', 'Works today'],
      ])}
  </section>`;
}

const cards = ({ picture }) => `<section class="wrap cards">
    <div class="card orange">
      <div><h2>Fix it from the&nbsp;bus</h2><p>The same editor works on your phone. Tap a text, change it, publish.</p></div>
      <div class="phone">${picture('phone', 'The Gesso editor on a phone. The price of ten roses is selected, with the buttons Add another price and Done below the page.', { sizes: '300px' })}</div>
    </div>
    <div class="card grey">
      <div><h2>Know what goes&nbsp;live</h2><p>Before you publish, you see the address, what a colleague changed, and what still needs a look.</p></div>
      <div class="panel">${picture('publish', 'The panel before publishing. It names the address of the new page, says that changes by Ana go online too, and asks for the description of a picture.', { sizes: '(min-width: 560px) 460px, calc(100vw - 90px)' })}</div>
    </div>
  </section>`;

const moving = ({ site }) => `<section class="wrap split" id="moving">
    <div>
      <h2>Bring your old site with&nbsp;you</h2>
      <p>From WordPress, Ghost, Webflow, Hugo, a spreadsheet or a feed. Look at the plan first. If you don’t like the result, take the import back.</p>
      ${link(`${site.docs}/import/`, 'How moving works', ' class="more"')}
    </div>
      ${rows([
        ['Posts and pages', 'With their dates, writers, categories and tags.'],
        ['Pictures and files', 'Fetched from the old site, with their descriptions.'],
        ['Your old addresses', 'Old links lead to the new pages. The plan lists those that cannot.'],
        ['Your menu', 'Taken over from the old site.'],
        ['Comments, forms and plugins', 'Stay behind. Gesso names them before you start.'],
      ])}
  </section>`;

const num = (value) => value.toLocaleString('en-US', { maximumFractionDigits: value < 10 ? 1 : 0 });
const time = (ms) => (ms < 1000 ? `${num(ms)} ms` : `${num(ms / 1000)} s`);

function speed({ site, speed: { place, systems } }) {
  const cell = (measured, value) => (measured ? (value ?? 'Not measured') : 'Not measured yet');
  const line = ([id, name, api]) => {
    const found = systems.find((one) => one.system === id);
    const label = id === 'gesso' ? 'Gesso<b class="dot">.</b>' : name;
    return `<tr><th scope="row">${label}${api ? '<sup>*</sup>' : ''}${found ? ` <small>${found.version}</small>` : ''}</th><td>${cell(found, found?.changeMs && time(found.changeMs))}</td><td>${cell(found, found?.memoryMB && `${num(found.memoryMB)} MB`)}</td></tr>`;
  };
  return `<section class="dark" id="speed">
    <div class="wrap split">
    <div>
      <h2>Check our speed yourself</h2>
      <p>Every system runs on the same computer with the same content. The scripts are public.</p>
      ${link(`${site.repo}/tree/main/bench`, 'Run the test yourself', ' class="more"')}
    </div>
    <div>
      <div class="scroll" tabindex="0" role="region" aria-labelledby="speed-table">
      <table>
        <caption id="speed-table">${place ? `${place.date}, ${place.machine}. ${place.posts} posts.` : 'Numbers come after the tests.'}</caption>
        <thead><tr><th scope="col">System</th><th scope="col">A change is live after</th><th scope="col">Memory at rest</th></tr></thead>
        <tbody>
          ${SYSTEMS.map(line).join('\n          ')}
        </tbody>
      </table>
      </div>
      <p class="note">* Has no website of its own. Its time is that of its API.</p>
    </div>
    </div>
  </section>`;
}

function install({ site }) {
  const [label, lines, note] = site.install
    ? ['Linux and macOS', [`curl -fsSL ${site.install} | sh`, 'gesso'], `Then open localhost:4848 and name your site. The docs have the way for ${link(`${site.docs}/install/`, 'Windows and Docker')}.`]
    : ['From the source', [`git clone ${site.repo}`, 'cd gessocms', '(cd editor &amp;&amp; npm ci &amp;&amp; npm run build)', 'cargo run --release -p gesso-server'],
      `There is no download yet: the first release is in work. Until then you need Rust and Node 24. Then open localhost:4848 and name your site. ${link(`${site.docs}/install/`, 'More about installing')}`];
  return `<section class="wrap split" id="install">
    <div>
      <h2>One program. One&nbsp;folder. Yours.</h2>
      <p>Run it on your computer or on a small server. Your content is one folder that you can copy. Open source under AGPL-3.0, and you can take everything with you.</p>
    </div>
    <div>
      <div class="code"><p><span>${label}</span><button type="button" class="button plain small" data-copy hidden>Copy</button></p><pre tabindex="0"><code>${lines.join('\n')}</code></pre></div>
      <p class="note">${note}</p>
    </div>
  </section>`;
}

export const home = (d) => `${head({
  ...d, path: '/', title: 'Gesso. Click your website. Change it.',
  description: 'Gesso is a free, open-source CMS. You edit the page itself, and your visitors get plain files from your own server.',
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

${site.install ? '' : 'There is no release yet. Until then it is built from the source.\n\n'}- [Docs](${site.docs}): how to install, write, publish and move from another system
- [Install](${site.docs}/install/)
- [Moving from WordPress, Ghost, Webflow, files or a feed](${site.docs}/import/)
- [Connecting AI apps](${site.docs}/ai-apps/)
- [API](${site.docs}/api/)
- [Source](${site.repo})
`;
