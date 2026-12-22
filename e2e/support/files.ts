// Files in the media library: taking them in, showing them, linking to them, and what a
// file that pretends to be something else can do, which has to be nothing.
import type { Browser, Page } from 'playwright-core';
import { publishAndVisit, withSite } from './parity.ts';

interface Payload {
  name: string;
  mimeType: string;
  buffer: Buffer;
}
const payload = (name: string, mimeType: string, data: string | Buffer): Payload => ({
  name,
  mimeType,
  buffer: Buffer.isBuffer(data) ? data : Buffer.from(data, 'latin1'),
});

/** One page that says `text`. `after` goes behind the end of the file. */
function pdf(text: string, extra = '', after = ''): string {
  const draw = `BT /F1 24 Tf 40 90 Td (${text}) Tj ET`;
  const parts = [
    `<< /Type /Catalog /Pages 2 0 R ${extra} >>`,
    '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
    '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>',
    `<< /Length ${draw.length} >>\nstream\n${draw}\nendstream`,
    '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>',
  ];
  let out = '%PDF-1.4\n';
  const at = parts.map((part, i) => {
    const start = out.length;
    out += `${i + 1} 0 obj\n${part}\nendobj\n`;
    return start;
  });
  const table = out.length;
  out += `xref\n0 6\n0000000000 65535 f \n${at.map((n) => `${String(n).padStart(10, '0')} 00000 n \n`).join('')}`;
  return `${out}trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n${table}\n%%EOF\n${after}`;
}

/** Half a second of a tone. */
function wav(): Buffer {
  const rate = 8000;
  const out = Buffer.alloc(44 + rate);
  out.write('RIFF', 0, 'latin1');
  out.writeUInt32LE(36 + rate, 4);
  out.write('WAVEfmt ', 8, 'latin1');
  for (const [value, at, size] of [[16, 16, 4], [1, 20, 2], [1, 22, 2], [rate, 24, 4], [rate * 2, 28, 4], [2, 32, 2], [16, 34, 2]] as const) {
    if (size === 4) out.writeUInt32LE(value, at);
    else out.writeUInt16LE(value, at);
  }
  out.write('data', 36, 'latin1');
  out.writeUInt32LE(rate, 40);
  for (let i = 0; i < rate / 2; i++) out.writeInt16LE(Math.round(8000 * Math.sin(i / 3)), 44 + i * 2);
  return out;
}

/** A second of video, recorded by the browser itself. */
async function webm(page: Page): Promise<Buffer> {
  const bytes = await page.evaluate(async () => {
    const canvas = document.createElement('canvas');
    canvas.width = 320;
    canvas.height = 180;
    const draw = canvas.getContext('2d')!;
    const recorder = new MediaRecorder(canvas.captureStream(15), { mimeType: 'video/webm;codecs=vp8' });
    const parts: Blob[] = [];
    recorder.ondataavailable = (event) => parts.push(event.data);
    const stopped = new Promise((done) => (recorder.onstop = done));
    recorder.start();
    for (let i = 0; i < 15; i++) {
      draw.fillStyle = `hsl(${i * 20} 60% 50%)`;
      draw.fillRect(0, 0, 320, 180);
      await new Promise((done) => setTimeout(done, 66));
    }
    recorder.stop();
    await stopped;
    return [...new Uint8Array(await new Blob(parts).arrayBuffer())];
  });
  return Buffer.from(bytes);
}

const VTT = 'WEBVTT\n\n00:00.000 --> 00:01.000\nWelcome to the workshop\n';

const send = (page: Page, file: Payload) =>
  page.evaluate(
    async ([name, type, data]) => {
      const form = new FormData();
      form.append('file', new File([Uint8Array.from(atob(data), (c) => c.charCodeAt(0))], name, { type }));
      const csrf = /gesso_csrf=([^;]+)/.exec(document.cookie)?.[1] ?? '';
      const res = await fetch('/api/editor/media', { method: 'POST', headers: { 'x-csrf-token': csrf }, body: form });
      const body = await res.json().catch(() => null);
      return { status: res.status, src: res.ok ? String(body.src) : '' };
    },
    [file.name, file.mimeType, file.buffer.toString('base64')] as const,
  );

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
