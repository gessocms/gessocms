// Code from other services: a newsletter, comments and a checkout. The services are stand-ins that the browser is answered by.
import type { Browser, Page, Route } from 'playwright-core';
import { call, withSite } from './parity.ts';
import { button } from './screens.ts';

const html = (route: Route, body: string) => route.fulfill({ contentType: 'text/html', body: `<!doctype html><html lang="en"><title>Stand-in</title><body>${body}</body></html>` });

/** What a newsletter service gives to paste: a form, and a script from its own host. It also tries what the frame forbids. */
const NEWSLETTER = `<form action="https://news.example.com/join" method="post">
<label>Email <input type="email" name="email" required></label> <button>Sign up</button></form>
<p id="says"></p><p id="tries"></p>
<script src="https://js.news.example.com/form.js"></script>`;
const FORM_JS = `document.getElementById('says').textContent = 'One letter a month.';
const tries = [];
try { tries.push(parent.document.title ? 'read the page' : ''); } catch { tries.push('no page'); }
try { tries.push(localStorage.length + ' stored'); } catch { tries.push('no storage'); }
fetch('https://other.example.com/in').then(() => 'sent elsewhere', () => 'nothing sent').then((sent) => { document.getElementById('tries').textContent = [...tries, sent].join(', '); });`;

/** `look` can take pictures of the screens on the way. */
export function codeFromOutside(browser: Browser, bin: string, look: (page: Page, name: string) => Promise<unknown> = async () => {}) {
  return withSite(browser, bin, 'blog', async ({ base, editor, pages }) => {
    const about = pages.find(({ slug }) => slug === 'about')!;
    const publish = () => call(editor, 'POST', `/api/editor/pages/${about.id}/publish`, {});
    const guests = await browser.newContext({ viewport: { width: 390, height: 844 } });
    const seen: string[] = [];
    let joined = '';
    try {
      await guests.route((url) => url.hostname !== 'localhost', (route) => {
        const asked = route.request();
        const { hostname, pathname } = new URL(asked.url());
        seen.push(hostname);
        if (hostname === 'js.news.example.com') return route.fulfill({ contentType: 'text/javascript', body: FORM_JS });
        if (hostname === 'news.example.com') return (joined = asked.postData() ?? ''), html(route, '<p>Thank you.</p>');
        if (hostname === 'talk.example.com') return html(route, `<h2>Comments on ${pathname.slice(1)}</h2><p>Lovely bread.</p>`);
        if (hostname === 'pay.example.com') return html(route, pathname === '/paid' ? '<p>Paid.</p>' : '<form action="/paid"><button>Pay 12 euros</button></form>');
        return route.abort();
      });
      await publish();
      const guest = await guests.newPage();
      const live = async (until: (page: string) => boolean) => {
        for (let i = 0; ; i++) {
          const answer = await guest.goto(`${base}/about/`);
          if (until(await answer!.text())) return answer!;
          if (i > 50) throw new Error('the page was not published');
          await guest.waitForTimeout(100);
        }
      };
      const before = (await live((page) => page.includes('</html>'))).headers()['content-security-policy'];

      await editor.goto(`${base}/editor/?tab=Outside%20code`);
      await editor.getByText('Nothing yet').waitFor();
      await look(editor, 'outside-empty');
      const add = async (name: string, fill: (at: ReturnType<Page['locator']>) => Promise<void>) => {
        await button(editor, 'Add one').click();
        const at = editor.locator('fieldset').last();
        await at.getByLabel('Name').fill(name);
        await fill(at);
      };
      await add('Newsletter', async (at) => {
        await at.getByRole('radio', { name: 'Code to paste' }).check();
        await at.getByLabel('Code', { exact: true }).fill(NEWSLETTER);
        await at.getByLabel('Hosts it may reach').fill('https://news.example.com/join');
        await at.getByLabel('Height in pixels').fill('200');
      });
      await button(editor, 'Save').click();
      const refused = await editor.getByText('Write only the host, such as js.example.com.').innerText();
      await look(editor, 'outside-refused');
      await editor.getByLabel('Hosts it may reach').fill('news.example.com\njs.news.example.com');
      const elsewhere = (address: string, height: string) => async (at: ReturnType<Page['locator']>) => {
        await at.getByRole('textbox', { name: 'An address' }).fill(address);
        await at.getByLabel('Height in pixels').fill(height);
      };
      await add('Comments', elsewhere('https://talk.example.com/bread', '300'));
      await add('Checkout', elsewhere('https://pay.example.com/bread', '160'));
      await button(editor, 'Save').click();
      await editor.waitForFunction(() => [...document.querySelectorAll('button')].some((one) => one.textContent === 'Save' && one.disabled));
      await look(editor, 'outside-saved');

      await editor.goto(`${base}/editor/?page=${about.id}#design`);
      for (const name of ['Newsletter', 'Comments', 'Checkout']) {
        await editor.locator('select[aria-label="Add block"]').selectOption({ label: name });
        await editor.frameLocator('iframe[title="Page canvas"]').locator('.gesso-embed', { hasText: name }).waitFor();
      }
      await look(editor, 'outside-placed');
      await editor.evaluate(() => (globalThis as unknown as { __gesso: { flushPersist(): Promise<void> } }).__gesso.flushPersist());
      await publish();

      const page = await live((body) => body.includes('gesso-code'));
      const letter = guest.frameLocator('iframe[title="Newsletter"]');
      await letter.getByText('nothing sent').waitFor();
      const tried = await letter.locator('#tries').innerText();
      await look(guest, 'outside-live');
      await letter.getByLabel('Email').fill('ada@example.com');
      await letter.getByRole('button', { name: 'Sign up' }).click();
      await letter.getByText('Thank you.').waitFor();
      const comments = await guest.frameLocator('iframe[title="Comments"]').getByRole('heading').innerText();
      const till = guest.frameLocator('iframe[title="Checkout"]');
      await till.getByRole('button', { name: 'Pay 12 euros' }).click();
      await till.getByText('Paid.').waitFor();
      const policy = page.headers()['content-security-policy'];
      const reached = [...new Set(seen)].sort();

      const { entries } = await call<{ entries: unknown[] }>(editor, 'GET', '/api/editor/audit');
      const logged = JSON.stringify(entries).includes('code.update');

      // Switched off, nothing of it is left on the page.
      await editor.goto(`${base}/editor/?tab=Outside%20code`);
      await editor.getByLabel('Let code from other services onto the pages').uncheck();
      await button(editor, 'Save').click();
      await editor.waitForFunction(() => [...document.querySelectorAll('button')].some((one) => one.textContent === 'Save' && one.disabled));
      await publish();
      const off = await live((body) => !body.includes('gesso-code'));
      return {
        refused, tried, joined, comments, reached, logged,
        named: ['https://talk.example.com', 'https://pay.example.com'].every((host) => policy.includes(host)) && !/(script|connect|form)[^;]*example\.com/.test(policy),
        asBefore: off.headers()['content-security-policy'] === before,
      };
    } finally {
      await guests.close();
    }
  });
}
