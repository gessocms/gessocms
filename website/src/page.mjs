// The structure of the website. Its words are in src/words, one file for each language. scripts/build.mjs fills in the data and writes the files.
import en from './words/en.mjs';
import es from './words/es.mjs';
import pt from './words/pt-BR.mjs';

/** The first one is what a reader gets whose language is not here. */
export const LANGUAGES = [en, pt, es];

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
/** {Words} stay on one line as long as they fit on one. */
const keep = (text) => text.replace(/\{(.*?)\}/g, '<span class="keep">$1</span>');
/** [Words] are a link to there. */
const linked = (text, href) => text.replace(/\[(.*?)\]/, (all, words) => link(href, words));
/** A row whose words have a link in them. */
const row = ([name, text], href) => [name, linked(text, href)];

/** Where the page stands in each language, for search engines and for whoever changes it. */
const others = (site) => [...LANGUAGES.map(({ lang, path }) => [lang, path]), ['x-default', LANGUAGES[0].path]].map(([lang, path]) => `<link rel="alternate" hreflang="${lang}" href="${site.url}${path}">`).join('\n');

function head({ site, t, title, description, path, hash, style }) {
  return `<!doctype html>
<html lang="${t.lang}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>${title}</title>
${path ? `<meta name="description" content="${description}">
<link rel="canonical" href="${site.url}${path}">
${others(site)}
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
<script type="module" src="/${hash('page.js')}"></script>
</head>
<body>
<a class="skip" href="#content">${t.skip}</a>`;
}

/** The language of this page, which opens the list of all, each named in itself. Links, so it works without a script and search engines follow them. */
const languages = (t) => `<details class="languages">
    <summary><svg viewBox="0 0 20 20" width="18" height="18" aria-hidden="true"><circle cx="10" cy="10" r="7.25"/><path d="M2.75 10h14.5M10 2.75c4 4 4 10.5 0 14.5M10 2.75c-4 4-4 10.5 0 14.5"/></svg><span><span class="unseen">${t.languages}: </span>${t.name}</span><svg class="down" viewBox="0 0 12 12" width="12" height="12" aria-hidden="true"><path d="M2.5 4.5 6 8l3.5-3.5"/></svg></summary>
    <ul>${LANGUAGES.map((one) => `<li>${link(one.path, one.name, ` lang="${one.lang}" hreflang="${one.lang}"${one === t ? ' aria-current="true"' : ''}`)}</li>`).join('')}</ul>
  </details>`;

const top = ({ site, t, speed, wordmark }) => {
  const links = [[`${t.path}#what`, t.whatItDoes], [`${t.path}#examples`, t.examples], [`${t.path}#pricing`, t.pricing], ...(speed.place ? [[`${t.path}#speed`, t.speed]] : []), [site.docs, t.docs], [site.repo, 'GitHub']].map(([href, text]) => link(href, text));
  return `<header class="top wrap">
  <a class="name" href="${t.path}" aria-label="${t.start}">${wordmark}</a>
  <nav class="wide" aria-label="${t.main}">${links.join('')}</nav>
  ${languages(t)}
  <a class="button small" href="${t.path}#install">${site.install ? t.install : t.get}</a>
  <details class="narrow">
    <summary aria-label="${t.menu}"><svg viewBox="0 0 20 20" width="20" height="20" aria-hidden="true"><path d="M3 6h14M3 10h14M3 14h14"/></svg></summary>
    <nav aria-label="${t.main}">${links.join('')}${languages(t)}</nav>
  </details>
</header>`;
};

const foot = ({ site, t, wordmark }) => `<footer class="wrap">
  <a class="name" href="${t.path}" aria-label="${t.start}">${wordmark}</a>
  <nav aria-label="${t.more}">${[
    [site.docs, t.docs], [site.repo, 'GitHub'], [`${site.repo}/blob/main/SECURITY.md`, t.security], [`${site.repo}/blob/main/LICENSE`, t.license],
  ].map(([href, text]) => link(href, text)).join('')}</nav>
</footer>
</body>
</html>
`;

function hero({ site, t, brush, picture }) {
  return `<section class="hero wrap">
    <div class="lead">
      <h1>${keep(t.headline)}</h1>
      <p>${t.lead}</p>
      <p class="buttons"><a class="button" href="#install">${site.install ? t.installGesso : t.build}</a>${site.demo ? link(site.demo, t.demo, ' class="button plain"') : link(site.docs, t.readDocs, ' class="button plain"')}</p>
${site.install ? '' : `      <p class="note">${t.noRelease}</p>\n`}    </div>
    <div class="brush" aria-hidden="true">${brush}</div>
    <figure>
      ${picture('edit', t.editAlt, { phone: 'phone-top', tablet: 'tablet', eager: true, sizes: '(min-width: 1240px) 1144px, 94vw' })}
      <figcaption>${t.editCaption}</figcaption>
    </figure>
  </section>`;
}

function apps({ site, t, picture }) {
  const how = docs(site, 'write/claude');
  if (site.suggestions) {
    return `<section class="wrap" id="what">
    <div class="beside">
      <h2>${keep(t.apps)}</h2>
      <div><p>${t.appsLead}</p>${link(how, t.connect, ' class="more"')}</div>
    </div>
    <figure>
      ${picture('review', t.reviewAlt, { phone: 'phone-review', tablet: 'tablet-review', sizes: '(min-width: 1240px) 1144px, 94vw' })}
      <figcaption>${t.reviewCaption}</figcaption>
    </figure>
      ${rows([t.never, t.without, t.speaks])}
  </section>`;
  }
  return `<section class="wrap split" id="what">
    <div>
      <h2>${keep(t.ai)}</h2>
      <p>${t.aiLead}</p>
      ${link(docs(site, 'write/ai-help'), t.aiHow, ' class="more"')}
    </div>
      ${rows([t.aiNeed, t.never, row(t.aiApps, how)])}
  </section>`;
}

const cards = ({ t, picture }) => `<section class="wrap cards">
    <div class="card orange">
      <div><h2>${keep(t.phone[0])}</h2><p>${t.phone[1]}</p></div>
      <div class="phone">${picture('phone', t.phoneAlt, { sizes: '300px' })}</div>
    </div>
    <div class="card grey">
      <div><h2>${keep(t.live[0])}</h2><p>${t.live[1]}</p></div>
      <div class="panel">${picture('publish', t.liveAlt, { phone: 'phone-publish', phoneSizes: '(min-width: 520px) 460px, calc(100vw - 60px)', sizes: '460px' })}</div>
    </div>
  </section>`;

/** Sites that scripts/examples.mjs made from the starters. They open as they were published. */
const finished = ({ site, t, examples, picture }) => `<section class="wrap" id="examples">
    <div class="beside">
      <h2>${keep(t.finished)}</h2>
      <div><p>${t.finishedLead}</p>${link(docs(site, 'run/first-site'), t.finishedHow, ' class="more"')}</div>
    </div>
    <ul class="sites">
      ${examples.map(({ id, title }) => `<li><a href="/examples/${id}/">${picture(`example-${id}`, t.kinds[id][1], { plain: true, sizes: '(min-width: 1240px) 362px, (min-width: 992px) 30vw, (min-width: 520px) 45vw, 92vw' })}<strong>${t.kinds[id][0]}</strong><span>${title}</span></a></li>`).join('\n      ')}
    </ul>
  </section>`;

const moving = ({ site, t }) => `<section class="wrap split" id="moving">
    <div>
      <h2>${keep(t.moving)}</h2>
      <p>${t.movingLead}</p>
      ${link(docs(site, 'run/import'), t.movingHow, ' class="more"')}
    </div>
      ${rows(t.moves)}
  </section>`;

const num = (t, value) => value.toLocaleString(t.number, { maximumFractionDigits: value < 10 ? 1 : 0 });
const time = (t, ms) => (Math.round(ms) < 1000 ? `${num(t, Math.round(ms))} ms` : `${num(t, ms / 1000)} s`);

/** Nothing at all until there are results: a large band without a number says less than no band. */
function speed({ site, t, speed: { place, systems } }) {
  if (!place) return '';
  const more = (text) => link(`${site.repo}/tree/main/bench`, text, ' class="more"');
  const section = (left, right) => `<section class="dark" id="speed">
    <div class="wrap split">
    <div>
      <h2>${t.check}</h2>
      ${left}
    </div>
    <div>
      ${right}
    </div>
    </div>
  </section>`;
  /** One table: the name of each system, its time for a change, its memory. */
  const table = (id, [caption, column], key, list) => `<div class="scroll" role="region" aria-labelledby="${id}">
      <table>
        <caption id="${id}">${caption}</caption>
        <thead><tr><th scope="col">${t.system}</th><th scope="col">${column}</th><th scope="col">${t.memory}</th></tr></thead>
        <tbody>
          ${list.map(([id, name]) => {
            const found = systems.find((one) => one.system === id);
            return `<tr><th scope="row">${id === 'gesso' ? 'Gesso<b class="dot">.</b>' : t.systems[id] ?? name} <small>${found.version}</small></th><td>${time(t, found[key])}</td><td>${num(t, found.memoryMB)} MB</td></tr>`;
          }).join('\n          ')}
        </tbody>
      </table>
      </div>`;
  return section(`<p>${t.measured}</p>
      ${more(t.runIt)}`, `<p class="note">${t.place(place)}</p>
      ${table('speed-website', t.websites, 'websiteMs', SYSTEMS.filter(([, , api]) => !api))}
      <p class="note">${t.websites[2]}</p>
      ${table('speed-api', t.apis, 'apiMs', SYSTEMS.filter(([id, , api]) => api || id === 'gesso'))}
      <p class="note">${t.apis[2]}</p>`);
}

function install({ site, t }) {
  const how = docs(site, 'run/install');
  const [label, lines, note] = site.install
    ? [t.linux, [`curl -fsSL ${site.install} | sh`, '~/.local/bin/gesso'], t.installNote]
    : [t.build, [`git clone ${site.repo}`, 'cd gessocms', '(cd editor &amp;&amp; npm ci &amp;&amp; npm run build)', 'cargo build --release --locked -p gesso', './target/release/gesso'], t.buildNote];
  return `<section class="wrap split" id="install">
    <div>
      <h2>${t.own}</h2>
      <p>${t.ownLead}</p>
      <p>${t.free}</p>
    </div>
    <div>${site.install ? '' : `
      <p class="ahead">${linked(t.ahead, site.repo)}</p>`}
      <div class="code"><p><span>${label}</span><button type="button" class="button plain small" data-copied="${t.copied}" data-select="${t.select}" hidden>${t.copy}</button></p><pre role="region" aria-label="${t.commands}"><code>${lines.join('\n')}</code></pre></div>
      <p class="note">${linked(note, how)}</p>
      <p class="unseen" role="status"></p>
      ${rows([t.team, t.several, row(t.places, docs(site, 'run/locations')), row(t.programs, docs(site, 'build/content-api'))])}
    </div>
  </section>`;
}

/** Who answers for the program, and how to reach them. */
const stand = ({ site, t }) => `<section class="wrap split" id="promise">
    <div>
      <h2>${keep(t.stand)}</h2>
      <p>${t.standLead}</p>
      ${link(`${site.repo}/blob/main/docs/ROADMAP.md`, t.standPlan, ' class="more"')}
    </div>
      ${rows(t.stands.map((one, i) => row(one, `${site.repo}/${['issues/new/choose', 'blob/main/SECURITY.md'][i]}`)))}
  </section>`;

/** The first plan is the program itself. Behind the others stands a person who answers mail. */
const pricing = ({ site, t }) => `<section class="wrap" id="pricing">
    <div class="beside">
      <h2>${keep(t.cloud)}</h2>
      <div><p>${t.cloudLead}</p></div>
    </div>
    <ul class="plans">
      ${t.plans.map(([name, price, per, brings], i) => `<li><h3>${name}</h3><p><strong>${price}</strong> ${per}</p><ul>${brings.map((one) => `<li>${one}</li>`).join('')}</ul>${i ? link(`mailto:${site.sales}?subject=Gesso%20Cloud:%20${encodeURIComponent(LANGUAGES[0].plans[i][0])}`, i === t.plans.length - 1 ? t.write : t.begin, ' class="button plain small"') : link('#install', site.install ? t.installGesso : t.build, ' class="button small"')}</li>`).join('\n      ')}
    </ul>
      ${rows(t.cloudMore.map((one) => row(one, `mailto:${site.sales}`)))}
  </section>`;

export const home = ({ t = LANGUAGES[0], ...more }) => {
  const d = { ...more, t };
  return `${head({ ...d, path: t.path, title: t.title, description: t.description })}
${top(d)}
<main id="content">
  ${hero(d)}
  ${apps(d)}
  ${cards(d)}
  ${finished(d)}
  ${moving(d)}
  ${speed(d)}
  ${install(d)}
  ${stand(d)}
  ${pricing(d)}
</main>
${foot(d)}`;
};

export const missing = ({ t = LANGUAGES[0], ...more }) => {
  const d = { ...more, t };
  return `${head({ ...d, title: t.lost })}
${top(d)}
<main id="content" class="missing wrap">
  <div class="lead">
    <h1>${t.lostHead}</h1>
    <p>${t.lostLead}</p>
    <p class="buttons"><a class="button" href="${t.path}">${t.toStart}</a></p>
  </div>
  <div class="brush" aria-hidden="true">${d.brush}</div>
</main>
${foot(d)}`;
};

/** For programs that read websites instead of looking at them. */
export const plain = ({ site }) => `# Gesso

> Gesso (GessoCMS) is a free, open-source CMS. People edit the page itself, and it publishes plain HTML files. It is one program with one folder of data, written in Rust, under AGPL-3.0.

${site.install ? '' : 'There is no release yet. Until then it is built from source.\n\n'}- [Docs](${site.docs}): how to install, write, publish and move from another system
- [Install](${docs(site, 'run/install')})
- [Prices: free on your own server, or hosted by us](${site.url}/#pricing)
- [Moving from WordPress, Ghost, Webflow, files or a feed](${docs(site, 'run/import')})
- [Connecting AI apps](${docs(site, 'write/claude')})
- [API](${docs(site, 'build/content-api')})
- [Examples](${site.url}/#examples): finished sites made from the starters
- [Source](${site.repo})
`;
