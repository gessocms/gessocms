// Files in the media library: taking them in, showing them, linking to them, and what a
// file that pretends to be something else can do, which has to be nothing.
import type { Browser, Page } from 'playwright-core';
import { call, publishAndVisit, withSite } from './parity.ts';
import { payload, pdf, send, VTT, wav, webm, type Payload } from './samples.ts';

/** Upload files in the library, look at them there, link a button to one and visit the published page. */
export function useFiles(browser: Browser, bin: string): Promise<{
  refused: string[]; language: string[]; captions: string[]; sound: number; visitor: (string | number)[];
}> {
  return withSite(browser, bin, 'north-studio', async (site) => {
    const { base, editor, visitor, pages } = site;
    await editor.setViewportSize({ width: 1440, height: 900 });
    await editor.goto(`${base}/editor/?tab=Pages`);
    const film = await webm(editor);
    await editor.getByRole('button', { name: 'Media', exact: true }).click();
    const library = editor.getByRole('dialog', { name: 'Media library' });
    const button = (name: string) => library.getByRole('button', { name, exact: true });
    await library.getByLabel('Files to upload').setInputFiles([
      payload('Menu.pdf', 'application/pdf', pdf('Menu')),
      payload('Bell.wav', 'audio/wav', wav()),
      payload('Tour.webm', 'video/webm', film),
      payload('notes.html', 'text/html', '<h1>Notes</h1>'),
    ]);
    await button('Upload').click();
    await library.getByText('Uploaded 3 files.').waitFor();
    const refused = await library.getByRole('list', { name: 'Uploads' }).locator('li').allInnerTexts();
    await button('Remove notes.html').click();

    await button('Videos').click();
    await button('Menu.pdf').waitFor({ state: 'detached' });
    await button('Tour.webm').click();
    await library.getByLabel('Captions file').setInputFiles(payload('Tour.en.vtt', 'text/vtt', VTT));
    await library.getByLabel('Name in the player').waitFor();
    const language = [await library.getByLabel('Language').inputValue(), await library.getByLabel('Name in the player').inputValue()];
    await button('Save captions').click();
    await library.getByText('Saved Tour.webm.').waitFor();
    const player = library.locator('video.asset-preview');
    const captions = await player.evaluate(async (video: HTMLVideoElement) => {
      video.muted = true;
      await video.play();
      const track = video.textTracks[0];
      while (!track?.cues?.length) await new Promise((done) => setTimeout(done, 50));
      return [track.label, track.mode, (track.cues[0] as VTTCue).text];
    });
    await button('Audio').click();
    await button('Bell.wav').click();
    const sound = await library.locator('audio').evaluate(async (sound: HTMLAudioElement) => {
      while (!sound.duration) await new Promise((done) => setTimeout(done, 50));
      return sound.duration;
    });
    await button('Close media library').click();

    const home = pages.find((page) => !page.slug)!;
    await editor.goto(`${base}/editor/?page=${home.id}#design`);
    await editor.locator('select[aria-label="Add block"]').selectOption({ label: 'Button' });
    await editor.getByLabel('Button label').fill('See the menu');
    await editor.getByRole('button', { name: 'Link to a file' }).click();
    const chooser = editor.getByRole('dialog', { name: 'Choose a file' });
    await chooser.getByRole('button', { name: 'Menu.pdf', exact: true }).click();
    await editor.getByText('Menu.pdf').waitFor();
    await editor.evaluate(() => (globalThis as unknown as { __gesso: { flushPersist(): Promise<void> } }).__gesso.flushPersist());
    await publishAndVisit(site, home);
    const link = visitor.getByRole('link', { name: 'See the menu' });
    const answer = await visitor.request.get(new URL((await link.getAttribute('href'))!, base).href, { headers: { range: 'bytes=0-4' } });
    return {
      refused, language, captions, sound,
      visitor: [answer.status(), await answer.text(), answer.headers()['content-type'], answer.headers()['content-disposition']],
    };
  });
}

/** Files that hold a script. Every one is refused, or opens without running it. */
export function openHostileFiles(browser: Browser, bin: string): Promise<{ taken: string[]; refused: string[]; ran: string[] }> {
  return withSite(browser, bin, 'north-studio', async ({ base, editor, visitor }) => {
    const script = `<script>try{localStorage.ran=1}catch(e){}document.title='ran';fetch('/ran')</script>`;
    const page = `<!doctype html><html><body>${script}<img src=x onerror="fetch('/ran')"></body></html>`;
    const film = await webm(editor);
    const files = [
      payload('page.pdf', 'application/pdf', page),
      payload('late.pdf', 'application/pdf', page + pdf('late')),
      payload('both.pdf', 'application/pdf', pdf('both', '', page)),
      payload('action.pdf', 'application/pdf', pdf('action', "/OpenAction << /S /JavaScript /JS (app.launchURL('/ran');fetch('/ran')) >>")),
      payload('picture.svg', 'image/svg+xml', `<svg xmlns="http://www.w3.org/2000/svg" onload="fetch('/ran')"><script>fetch('/ran')</script><rect width="9" height="9"/></svg>`),
      payload('page.svg', 'image/svg+xml', page),
      payload('photo.gif', 'image/gif', `GIF89a/*${page}*/=1;fetch('/ran')`),
      payload('sound.wav', 'audio/wav', Buffer.concat([wav(), Buffer.from(page)])),
      payload('sound.mp3', 'audio/mpeg', page),
      payload('film.webm', 'video/webm', Buffer.concat([film, Buffer.from(page)])),
      payload('film.mp4', 'video/mp4', page),
      payload('notes.txt', 'text/plain', page),
      payload('table.csv', 'text/csv', `a,b\n1,"${script}"\n`),
      payload('words.vtt', 'text/vtt', `WEBVTT\n\n00:00.000 --> 00:01.000\n${script}\n`),
      payload('script.js', 'text/javascript', "fetch('/ran')"),
      payload('feed.xml', 'application/xml', `<?xml version="1.0"?><html xmlns="http://www.w3.org/1999/xhtml">${script}</html>`),
    ];
    const taken: string[] = [];
    const refused: string[] = [];
    const ran = new Set<string>();
    for (const file of files) {
      const { status, src } = await send(editor, file);
      if (!src) {
        refused.push(`${file.name} ${status}`);
        continue;
      }
      taken.push(file.name);
      for (const tab of [visitor, editor]) {
        const seen = (request: { url(): string }) => {
          if (new URL(request.url()).pathname === '/ran') ran.add(file.name);
        };
        tab.on('request', seen);
        await tab.goto(`${base}/healthz`);
        // In a frame and as a plugin, inside the site's own origin. The server's own policy may
        // refuse the frame, which is as good.
        await tab.evaluate(async (src) => {
          for (const tag of ['iframe', 'embed', 'object']) {
            const frame = document.createElement(tag);
            frame.setAttribute(tag === 'object' ? 'data' : 'src', src);
            document.documentElement.append(frame);
          }
          const code = Object.assign(document.createElement('script'), { src });
          document.documentElement.append(code);
          await new Promise((done) => setTimeout(done, 250));
        }, src);
        // By itself. Some of them only download.
        await tab.goto(base + src).catch(() => null);
        await tab.waitForTimeout(250);
        if ((await tab.title().catch(() => '')) === 'ran') ran.add(file.name);
        await tab.goto(`${base}/healthz`);
        if (await tab.evaluate(() => localStorage.getItem('ran'))) ran.add(file.name);
        tab.off('request', seen);
      }
      await editor.goto(`${base}/editor/`);
    }
    return { taken, refused, ran: [...ran] };
  });
}

/** Give a text files the way a person does: by dropping them on it, or with the names a file manager copies along. */
const give = (page: Page, how: 'drop' | 'paste', files: Payload[]) =>
  page.locator('.rt-text').evaluate(
    (text, [how, files]) => {
      const data = new DataTransfer();
      for (const [name, type, bytes] of files) data.items.add(new File([Uint8Array.from(atob(bytes), (c) => c.charCodeAt(0))], name, { type }));
      const box = text.getBoundingClientRect();
      const at = { bubbles: true, cancelable: true, clientX: box.left + 20, clientY: box.bottom - 4 };
      if (how === 'paste') data.setData('text/plain', files.map(([name]) => name).join('\r'));
      text.dispatchEvent(how === 'drop' ? new DragEvent('drop', { ...at, dataTransfer: data }) : new ClipboardEvent('paste', { ...at, clipboardData: data }));
    },
    [how, files.map((f) => [f.name, f.mimeType, f.buffer.toString('base64')] as const)] as const,
  );

/** Put a video, a recording and a file in a post, each in another way, and read it without JavaScript. */
export function filesInText(browser: Browser, bin: string) {
  return withSite(browser, bin, 'journal', async ({ base, editor }) => {
    await editor.setViewportSize({ width: 1440, height: 900 });
    await send(editor, payload('Tour.webm', 'video/webm', await webm(editor)));
    const { sites } = await call<{ sites: { id: string }[] }>(editor, 'GET', '/api/editor/sites');
    const { collections } = await call<{ collections: { id: string; slug: string }[] }>(editor, 'GET', `/api/editor/sites/${sites[0].id}/collections`);
    const posts = collections.find((c) => c.slug === 'posts')!.id;
    const { id } = await call<{ id: string }>(editor, 'POST', `/api/editor/collections/${posts}/items`, { data: { title: 'Our kitchen' } });
    await editor.goto(`${base}/editor/?item=${id}`);
    const text = editor.locator('.rt-text');
    await text.click();
    await editor.keyboard.type('/video');
    await editor.getByRole('option', { name: /^Video/ }).waitFor();
    await editor.keyboard.press('Enter');
    const library = editor.getByRole('dialog', { name: 'Choose a video' });
    await library.getByRole('button', { name: 'Tour.webm', exact: true }).click();
    await text.locator('video').waitFor();
    await give(editor, 'drop', [payload('Bell.wav', 'audio/wav', wav())]);
    await text.locator('audio').waitFor();
    await give(editor, 'paste', [payload('Price list.pdf', 'application/pdf', pdf('Prices'))]);
    await text.locator('.gesso-file').getByText('Price list').waitFor();
    await editor.keyboard.press('ArrowRight');
    await editor.keyboard.type('For 2026');
    await editor.locator('.save-state').getByText('Saved', { exact: true }).waitFor();
    await call(editor, 'POST', `/api/editor/items/${id}/publish`);
    const { data, path } = await call<{ data: { body: string }; path: string }>(editor, 'GET', `/api/editor/items/${id}`);
    const reader = await browser.newContext({ javaScriptEnabled: false, viewport: { width: 390, height: 844 } });
    try {
      const page = await reader.newPage();
      await page.goto(base + path);
      const shown = page.locator('.gesso-rich');
      return {
        saved: data.body.replace(/[0-9a-f]{64}/g, '…'),
        film: await shown.locator('video').evaluate(async (film: HTMLVideoElement) => {
          while (!film.videoWidth) await new Promise((done) => setTimeout(done, 50));
          return [film.videoWidth, film.controls];
        }),
        name: await shown.locator('audio').getAttribute('aria-label'),
        file: await shown.locator('.gesso-file').innerText(),
        wide: await page.evaluate(() => document.documentElement.scrollWidth),
      };
    } finally {
      await reader.close();
    }
  });
}

/** The small steps of a writer who uses the keyboard: a tag for several posts, a link to a file, a question to a colleague. */
export function everyday(browser: Browser, bin: string) {
  return withSite(browser, bin, 'north-studio', async ({ base, editor }) => {
    await send(editor, payload('Price list.pdf', 'application/pdf', pdf('Prices')));
    const { sites } = await call<{ sites: { id: string }[] }>(editor, 'GET', '/api/editor/sites');
    const posts = await call<{ id: string }>(editor, 'POST', `/api/editor/sites/${sites[0].id}/collections`, { name: 'Posts', kit: 'posts', related: true });
    const { collections } = await call<{ collections: { id: string; slug: string }[] }>(editor, 'GET', `/api/editor/sites/${sites[0].id}/collections`);
    const add = async (to: string, data: object) => (await call<{ id: string }>(editor, 'POST', `/api/editor/collections/${to}/items`, { data })).id;
    const tags = collections.find((c) => c.slug === 'tags')!.id;
    const [red, blue, slow] = [await add(tags, { name: 'Red' }), await add(tags, { name: 'Blue' }), await add(tags, { name: 'Slow' })];
    const ids = [await add(posts.id, { title: 'One', tags: [red] }), await add(posts.id, { title: 'Two', tags: [blue] })];
    const read = <T>(id: string) => call<{ data: T }>(editor, 'GET', `/api/editor/items/${id}`);

    await editor.goto(`${base}/editor/?collection=${posts.id}`);
    await editor.getByLabel('Choose all').check();
    await editor.locator('.bulk-bar').getByRole('button', { name: 'Change a field' }).click();
    const ask = editor.getByRole('dialog', { name: 'Change a field of 2 posts' });
    await ask.locator('select').first().selectOption({ label: 'Tags' });
    await ask.getByRole('combobox', { name: 'Tags' }).fill('Slow');
    await editor.getByRole('option', { name: /^Slow/ }).click();
    await ask.getByRole('button', { name: 'Change it' }).click();
    await editor.getByRole('dialog', { name: 'Done' }).getByRole('button', { name: 'Back to the list' }).click();
    const names = new Map([[red, 'Red'], [blue, 'Blue'], [slow, 'Slow']]);
    const tagged = await Promise.all(ids.map(async (id) => (await read<{ tags: string[] }>(id)).data.tags.map((tag) => names.get(tag))));

    await editor.goto(`${base}/editor/?item=${ids[0]}`);
    await editor.locator('.rt-text').click();
    await editor.keyboard.type('See the prices');
    for (let i = 0; i < 'prices'.length; i++) await editor.keyboard.press('Shift+ArrowLeft');
    await editor.keyboard.press('ControlOrMeta+k');
    await editor.getByRole('button', { name: 'Choose from this site' }).click();
    await editor.getByLabel('Search pages, items and files').fill('price');
    await editor.getByText('Price list.pdf').first().waitFor();
    await editor.keyboard.press('Enter');
    await editor.locator('.rt-text a').waitFor();
    await editor.locator('.save-state').getByText('Saved', { exact: true }).waitFor();
    const { body } = (await read<{ body: string }>(ids[0])).data;

    await editor.getByRole('button', { name: 'Comments', exact: true }).click();
    await editor.getByRole('dialog', { name: 'Comments' }).getByRole('button', { name: 'Comment on post' }).click();
    const comment = editor.locator('.comment-compose textarea');
    await comment.pressSequentially('Look, @par');
    await editor.getByRole('option', { name: /Parity/ }).waitFor();
    await editor.keyboard.press('Enter');
    return { tagged, body: body.replace(/[0-9a-f]{64}/g, '…'), comment: await comment.inputValue() };
  });
}
