import { readFileSync } from 'node:fs';
import { finished } from '../page.mjs';
import { broad, commands, docs, keep, next, opening, part, row, rows } from '../shared.mjs';
import words from '../words/pages/playground.mjs';

/** The first pictures of the example shop. Its files are named after what is in them. */
const PICTURES = [...readFileSync(new URL('../../examples/local-business/prices/index.html', import.meta.url), 'utf8').matchAll(/<img[^>]* src="([^"]+)\.webp"/g)].slice(0, 2).map(([, path]) => `${path}-480.webp`);
const COLORS = ['green', 'red', 'blue', 'violet'];

const quoted = (value) => JSON.stringify(value).replaceAll('&', '&amp;').replaceAll('"', '&quot;');

/** The page of the shop. In the draft each text is a button, for visitors it is a text. */
const shop = ({ name, texts, alts }, draft) => {
  const text = (key) => {
    const [what, says] = texts[key], more = `class="t-${key.replace(/\d/, '')}" data-text="${key}"`;
    return draft ? `<button type="button" ${more} data-name="${what}" aria-label="${what}: ${says}">${says}</button>` : `<span ${more}>${says}</span>`;
  };
  return `<div class="shop" data-color="green">
          <p class="sign">${name}</p>
          <div>
            ${text('title')}
            ${text('lead')}
            <ul>${PICTURES.map((src, i) => `
              <li><img src="${src}" width="480" height="360" alt="${alts[i]}"><div>${text(`name${i + 1}`)}${text(`price${i + 1}`)}</div></li>`).join('')}
            </ul>
          </div>
        </div>`;
};

const model = ({ w: { model: m } }) => `<section class="wrap" id="try">
    <div class="model" data-say="${quoted(m.say)}">
      <div class="half mine" role="group" aria-labelledby="mine">
        <div class="head"><h2 id="mine">${m.mine}</h2><p>${m.how}</p></div>
        ${shop(m, true)}
        <div class="tools">
          <fieldset><legend>${m.color}</legend>${COLORS.map((color, i) => `<label><input type="radio" name="color" value="${color}"${i ? '' : ' checked'}>${m.colors[i]}</label>`).join('')}</fieldset>
          <p class="state" data-state="live" aria-live="polite"><b aria-hidden="true"></b><span>${m.say.live}</span></p>
          <p class="buttons"><button type="button" class="button small publish">${m.publish}</button><button type="button" class="button plain small undo">${m.undo}</button></p>
        </div>
      </div>
      <div class="half" role="group" aria-labelledby="theirs">
        <div class="head"><h2 id="theirs">${m.theirs}</h2><p>${m.theirsLead}</p></div>
        ${shop(m, false)}
        <div class="tools">
          <p class="waits">${m.waits}</p>
          <table hidden><caption>${m.became}</caption><thead><tr><th scope="col">${m.before}</th><th scope="col">${m.now}</th></tr></thead><tbody></tbody></table>
        </div>
      </div>
    </div>
    <noscript><p class="note">${m.noScript}</p></noscript>
    <p class="note">${m.small}</p>
  </section>`;

const whole = ({ site, t, w, picture }) => broad({ id: 'editor', headline: w.whole, lead: w.wholeLead }, `<figure>
      ${picture('edit', t.editAlt, { phone: 'phone-top', tablet: 'tablet', sizes: '(min-width: 1240px) 1144px, 94vw' })}
      <figcaption>${w.wholeCaption}</figcaption>
    </figure>
      ${rows(w.more.map((one, i) => row(one, docs(site, ['write/sections', 'write/swap-a-picture', 'write/old-version', 'write/together', 'write/translate'][i]))))}`);

const cards = ({ t, w, picture }) => `<section class="wrap cards">
    <div class="card grey">
      <div><h2>${keep(w.asks[0])}</h2><p>${w.asks[1]}</p></div>
      <div class="panel">${picture('publish', t.liveAlt, { phone: 'phone-publish', phoneSizes: '(min-width: 520px) 460px, calc(100vw - 60px)', sizes: '460px' })}</div>
    </div>
    <div class="card orange">
      <div><h2>${keep(w.phone[0])}</h2><p>${w.phone[1]}</p></div>
      <div class="phone">${picture('phone', t.phoneAlt, { sizes: '300px' })}</div>
    </div>
  </section>`;

/** On a computer of one's own: Gesso itself, or the same demo that a server can give to everybody. */
const own = ({ site, t, w }) => {
  const program = site.install ? '~/.local/bin/gesso' : './target/release/gesso';
  /** Each box says in its own words what is in it. */
  const box = (label, line) => commands({ ...t, commands: label }, label, [line]);
  return part({ id: 'own', headline: w.own, lead: w.ownLead, more: [docs(site, 'run/install'), w.ownHow] }, `${site.install ? `${box(w.get, `curl -fsSL ${site.install} | sh`)}
      ` : ''}${box(w.start, program)}
      <p class="note">${w.startNote}</p>
      ${box(w.startDemo, `${program} --demo`)}
      <p class="note">${w.demoNote}</p>
      <p class="unseen" role="status"></p>`);
};

export default {
  id: 'playground', words, script: 'playground',
  main: (d) => {
    const { site, t, w } = d;
    return [
      // With a demo that is online, its door comes first and the model below it.
      opening(site.demo ? { headline: w.demoHeadline, lead: w.demoLead, buttons: [[site.demo, w.open], ['#try', w.orHere]], note: w.hour } : w),
      model(d), whole(d), cards(d), finished(d), own(d),
      next({ headline: w.end, lead: w.endLead, buttons: [[`${t.path}#install`, site.install ? t.installGesso : t.build], [docs(site, 'run/first-site'), w.first]] }),
    ].join('\n  ');
  },
};
