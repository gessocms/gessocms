// The structure of the start page. Its words are in src/words, one file for each language. The pages below it are in src/pages. scripts/build.mjs fills in the data and writes the files.
import { AGENTS } from './logos.mjs';
import { address, commands, docs, foot, head, keep, LANGUAGES, link, linked, row, rows, top } from './shared.mjs';

export { LANGUAGES };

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

/** Two more that bench/ measures. They do the same as another one with a cache, and as Astro, so only /benchmarks shows them. */
export const MORE = [
  ['wordpress-nginx-cache', 'WordPress with the cache of nginx'],
  ['static', 'Zola with nginx'],
];

/** For somebody whose AI agent does the work: a few sentences to paste, which lead it to public/start.md. They are shown when they cannot be copied. */
const agent = ({ site, t: { agent: a, select, copied } }) => `<div class="agent">
        <p>${a.or}</p>
        <div class="code"><button type="button" class="button plain small" data-copied="${copied}" data-select="${select}" hidden>${a.copy}</button><span class="marks" aria-hidden="true">${AGENTS.map(({ size, shapes }) => `<svg viewBox="0 0 ${size} ${size}" fill-rule="evenodd">${shapes.map(([color, d]) => `<path class="${color}" d="${d}"/>`).join('')}</svg>`).join('')}</span><p class="prompt" hidden><code>${a.prompt(`${site.url}/start.md`)}</code></p></div>
        <p class="names">${a.names} ${link('/start.md', a.read)}</p>
      </div>`;

function hero({ site, t, brush, picture }) {
  return `<section class="hero wrap">
    <div class="lead">
      <h1>${keep(t.headline)}</h1>
      <p>${t.lead}</p>
      <p class="buttons"><a class="button" href="#install">${site.install ? t.installGesso : t.build}</a>${site.demo ? link(site.demo, t.demo, ' class="button plain"') : link(address(t, 'playground'), t.tryHere, ' class="button plain"')}</p>
      ${agent({ site, t })}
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
export const finished = ({ site, t, examples, picture }) => `<section class="wrap" id="examples">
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
export function speed({ site, t, speed: { place, systems } }) {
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
      ${commands(t, label, lines)}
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
      ${link(address(t, 'changelog'), t.standNews, ' class="more"')}
    </div>
      ${rows(t.stands.map((one, i) => row(one, `${site.repo}/${['issues/new/choose', 'blob/main/SECURITY.md'][i]}`)))}
  </section>`;

/** Plans whose price depends on what somebody needs: they begin with a talk. */
const TALK = ['Franchise', 'Enterprise'];
/** One of the plans, as a card. The first one is the program itself. Behind the others stand people, with AI agents that help them answer. */
export const plan = ({ site, t }, i) => {
  const [name, price, per, brings] = t.plans[i], [id] = LANGUAGES[0].plans[i];
  return `<li><h3>${name}</h3><p><strong>${price}</strong> ${per}</p><ul>${brings.map((one) => `<li>${one}</li>`).join('')}</ul>${i ? link(`mailto:${site.sales}?subject=Gesso%20Cloud:%20${encodeURIComponent(id)}`, TALK.includes(id) ? t.write : t.begin, ' class="button plain small"') : link(`${t.path}#install`, site.install ? t.installGesso : t.build, ' class="button small"')}</li>`;
};

export const pricing = ({ site, t }) => `<section class="wrap" id="pricing">
    <div class="beside">
      <h2>${keep(t.cloud)}</h2>
      <div><p>${t.cloudLead}</p></div>
    </div>
    <ul class="plans">
      ${t.plans.map((one, i) => plan({ site, t }, i)).join('\n      ')}
    </ul>
      ${rows(t.cloudMore.map((one) => row(one, `mailto:${site.sales}`)))}
  </section>`;

export const home = ({ t = LANGUAGES[0], ...more }) => {
  const d = { ...more, t, id: '' };
  return `${head({ ...d, title: t.title, description: t.description })}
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
export const plain = ({ site, pages, guides }) => `# Gesso

> Gesso (GessoCMS) is a free, open-source CMS. People edit the page itself, and it publishes plain HTML files. It is one program with one folder of data, written in Rust, under AGPL-3.0.

${site.install ? '' : 'There is no release yet. Until then it is built from source.\n\n'}- [Docs](${site.docs}): how to install, write, publish and move from another system
- [Install](${docs(site, 'run/install')})
- [Build a website with Gesso, for AI agents](${site.url}/start.md): begin here when somebody asks you for a website
- [Prices: free on your own server, or hosted by us](${site.url}/pricing)
- [Moving from WordPress, Ghost, Webflow, files or a feed](${docs(site, 'run/import')})
- [Connecting AI apps](${docs(site, 'write/claude')})
- [API](${docs(site, 'build/content-api')})
- [Examples](${site.url}/#examples): finished sites made from the starters
- [Source](${site.repo})
${pages.filter(({ id }) => id !== 'pricing').map(({ id, words: { en } }) => `- [${en.name}](${site.url}/${id}): ${en.description}`).join('\n')}

## Docs

Each page is there as Markdown too: ${site.repo.replace('github.com', 'raw.githubusercontent.com')}/main/docs-site/content/run/install.md is ${docs(site, 'run/install')}.

${guides.map(({ title, pages: all }) => `### ${title}\n\n${all.map(({ id, title: name, about }) => `- [${name}](${docs(site, id)}): ${about}`).join('\n')}`).join('\n\n')}
`;
