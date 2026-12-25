// The AI of the editor with a key of one's own. A stand-in on this machine answers as a model would.
import { createServer } from 'node:http';
import type { AddressInfo } from 'node:net';
import type { Browser, Page } from 'playwright-core';
import { all, blockAt, canvasOf, openEditor, photo, saved, wordsOf, writeAtEnd, type Block } from './hands.ts';
import { call, withSite } from './parity.ts';
import { send } from './samples.ts';

type Shot = (page: Page, name: string) => Promise<unknown>;
type Mode = 'well' | 'slow' | 'limit' | 'refused';

const NEW_PAGE = (section: string) => JSON.stringify({
  title: 'Workshops', description: 'What you can learn here.', note: 'I made an opening and a closing.',
  blocks: [{ section, texts: { title: 'Learn to bake bread' } }, { kind: 'section', blocks: [{ kind: 'heading', level: 2, text: 'What it costs' }, { kind: 'text', text: 'A day is [price].' }] }],
});
const POST = JSON.stringify({ title: 'Open on Sunday', description: 'We open on Sundays now.', fields: { body: 'From May we open **on Sundays** too.\n\n- Bread\n- Rolls' } });

/** What the model says to what it is told. */
function answer(system: string, asked: string): string {
  if (system.includes('You describe a picture')) return 'A green field under a clear sky.';
  if (system.includes('what changed on it')) return 'The heading is new. It says “Baked before sunrise” now.';
  if (system.includes('You write a new page')) return asked.includes('could not be used') ? NEW_PAGE('opening') : NEW_PAGE('no-such-section');
  if (system.includes('You write a draft')) return POST;
  if (system.includes('You edit one page')) {
    const page = /The page:\n(\S+) /.exec(asked)?.[1];
    const heading = /\[(\w+)\] h1 /.exec(asked)?.[1];
    return JSON.stringify({ note: 'I made the heading shorter.', edits: [{ at: `${page}#${heading}`, do: 'set', value: 'Bread, early' }] });
  }
  if (asked.includes('Translate it: German')) return 'Frisch gebacken.';
  if (asked.includes('half as many words')) return 'Baked before sunrise.';
  return 'Written for you.';
}

/** Speaks as a provider does, piece by piece. */
export async function startModel() {
  const seen: string[] = [];
  const state = { mode: 'well' as Mode, gone: 0 };
  const server = createServer(async (req, res) => {
    const chunks: Buffer[] = [];
    for await (const chunk of req) chunks.push(chunk as Buffer);
    const { messages } = JSON.parse(Buffer.concat(chunks).toString()) as { messages: { content: string | { text?: string }[] }[] };
    const said = messages.map(({ content }) => (typeof content === 'string' ? content : content.map((part) => part.text ?? '[picture]').join('\n')));
    seen.push(said.join('\n---\n'));
    if (state.mode === 'limit') return res.writeHead(429, { 'content-type': 'application/json' }).end('{"error":{"message":"slow down"}}');
    res.writeHead(200, { 'content-type': 'text/event-stream' });
    const say = (event: unknown) => res.write(`data: ${JSON.stringify(event)}\n\n`);
    const refused = state.mode === 'refused';
    const words = refused ? '' : answer(said[0], said.slice(1).join('\n'));
    let open = true;
    res.on('close', () => {
      open = false;
      if (!res.writableFinished) state.gone += 1;
    });
    for (const piece of words.match(/[\s\S]{1,12}/g) ?? []) {
      if (!open) return;
      say({ choices: [{ delta: { content: piece } }] });
      await new Promise((done) => setTimeout(done, state.mode === 'slow' ? 400 : 15));
    }
    say({ choices: [{ delta: {}, finish_reason: refused ? 'content_filter' : 'stop' }] });
    say({ choices: [], usage: { prompt_tokens: 1200, completion_tokens: 80 } });
    res.end('data: [DONE]\n\n');
  });
  await new Promise<void>((done) => server.listen(0, '127.0.0.1', done));
  return { seen, state, base: `http://127.0.0.1:${(server.address() as AddressInfo).port}`, stop: () => new Promise((done) => (server.closeAllConnections(), server.close(done))) };
}

const button = (page: Page, name: string | RegExp) => page.getByRole('button', { name, exact: true });
const AI = /\bAI\b/;
const speaksOfAi = async (page: Page) => (await page.locator('body').innerText()).match(AI) !== null || (await page.getByRole('button', { name: AI }).count()) > 0;

/** Nothing speaks of it before there is a key. Then every place that offers it is used once. */
export async function askAi(browser: Browser, bin: string, shot: Shot = async () => {}) {
  const model = await startModel();
  try {
    return await withSite(browser, bin, 'blog', async ({ base, editor, pages }) => {
      const loaded: string[] = [];
      editor.on('request', (request) => /\/(assist|ai)[-.\w]*\.(js|css)/.test(request.url()) && loaded.push(request.url()));
      await editor.setViewportSize({ width: 1440, height: 900 });
      const home = pages.find((page) => !page.slug)!;
      const seen: Record<string, unknown> = {};

      // Without a key.
      await editor.goto(`${base}/editor/`);
      await editor.locator('.dashboard h1').first().waitFor();
      const before = [await speaksOfAi(editor)];
      const { root } = await call<{ root: Block }>(editor, 'GET', `/api/editor/pages/${home.id}`);
      const text = all(root).find((block) => block.kind === 'text' && wordsOf(block).length > 30)!;
      const { sites } = await call<{ sites: { id: string }[] }>(editor, 'GET', '/api/editor/sites');
      const rich = '01J00000000000000000000CA1';
      const node = { id: rich, kind: 'text', props: { text: '<p>We bake <strong>every</strong> morning, long before the sun rises over the town.</p>', rich: true }, style: {}, children: [] };
      await call(editor, 'POST', `/api/editor/sites/${sites[0].id}/pages/${home.id}/changes`, { keep: true, patch: [{ op: 'insert', parent: root.id, index: 0, node }] });
      await openEditor(editor, base, home.id);
      before.push(await speaksOfAi(editor));
      await blockAt(editor, text.id).click();
      await canvasOf(editor).getByRole('toolbar').first().waitFor();
      before.push((await canvasOf(editor).getByRole('button', { name: AI }).count()) > 0);
      await button(editor, 'Build').click();
      await editor.getByRole('tab', { name: 'Pages', exact: true }).waitFor();
      before.push((await editor.getByRole('tab', { name: 'AI', exact: true }).count()) > 0);
      await button(editor, 'Edit').click();
      seen.silent = !before.includes(true) && !loaded.length;

      // The key.
      await editor.goto(`${base}/editor/?tab=AI%20settings`);
      await editor.getByLabel('API key').fill('gesso-test-key-1234');
      await button(editor, 'Save key').click();
      await editor.getByText('ends in 1234').first().waitFor();
      await shot(editor, 'settings');

      // A post, from Home.
      await editor.goto(`${base}/editor/`);
      await button(editor, 'Draft a post').click();
      const dialog = editor.getByRole('dialog');
      await dialog.getByLabel('What is it about?').fill('We open on Sundays from May');
      await shot(editor, 'post-ask');
      await button(editor, 'Draft it').click();
      await button(editor, 'Open it').waitFor();
      await shot(editor, 'post-done');
      seen.post = await dialog.locator('strong').innerText();
      seen.used = await dialog.getByText(/tokens for this answer/).innerText();
      await button(editor, 'Open it').click();
      const body = editor.locator('.rt-text[contenteditable=true]').first();
      await body.waitFor();
      seen.body = await body.innerText();

      // Its text, shorter, and back with one undo.
      await body.click();
      await button(editor, 'Write with AI').first().click();
      await shot(editor, 'text-ask');
      await button(editor, 'Shorten').click();
      await button(editor, 'Use it').waitFor();
      await shot(editor, 'text-done');
      await button(editor, 'Use it').click();
      await body.getByText('Baked before sunrise.').waitFor();
      seen.shorter = await body.innerText();
      await body.press('ControlOrMeta+z');
      await body.getByText('on Sundays').waitFor();
      // An empty line stands behind a list, to write on in.
      seen.undone = (await body.innerText()).trimEnd() === seen.body;

      // Stopped halfway: the model hears it too, and nothing changes.
      model.state.mode = 'slow';
      await button(editor, 'Write with AI').first().click();
      await button(editor, 'Correct mistakes').click();
      await dialog.locator('.is-coming').waitFor();
      await shot(editor, 'text-coming');
      await button(editor, 'Cancel').click();
      seen.stopped = await dialog.locator('.is-coming').count();
      for (let i = 0; i < 50 && !model.state.gone; i++) await editor.waitForTimeout(100);
      seen.heard = model.state.gone;

      // What the provider refuses is said in words.
      model.state.mode = 'limit';
      await button(editor, 'Shorten').click();
      seen.limit = await dialog.getByRole('alert').locator('span').innerText();
      await shot(editor, 'limit');
      model.state.mode = 'refused';
      await dialog.getByRole('button', { name: 'Try again' }).click();
      await dialog.getByRole('alert').getByText(/declined|refused|does not want/i).waitFor();
      seen.refused = await dialog.getByRole('alert').locator('span').innerText();
      model.state.mode = 'well';
      await dialog.getByRole('button', { name: 'Close dialog' }).click();

      // A text of the page, in another language, from the tools at the block.
      await openEditor(editor, base, home.id);
      await blockAt(editor, text.id).click();
      await canvasOf(editor).getByRole('button', { name: /^Tools for/ }).click();
      await canvasOf(editor).getByRole('button', { name: 'Write with AI' }).click();
      await button(editor, 'Translate').click();
      await editor.getByLabel('Into which language?').fill('German');
      await button(editor, 'Suggest').click();
      await button(editor, 'Use it').click();
      await blockAt(editor, text.id).getByText('Frisch gebacken.').waitFor();
      await shot(editor, 'canvas');
      await saved(editor);
      const words = async () => wordsOf(all((await call<{ root: Block }>(editor, 'GET', `/api/editor/pages/${home.id}`)).root).find(({ id }) => id === text.id)!);
      seen.translated = await words();
      await button(editor, /^Undo/).first().click();
      await blockAt(editor, text.id).getByText('Frisch gebacken.').waitFor({ state: 'detached' });
      await saved(editor);
      seen.back = (await words()) === wordsOf(text);

      // Three chosen words of a formatted text on the canvas.
      await writeAtEnd(editor, rich);
      await editor.keyboard.press('ControlOrMeta+a');
      await canvasOf(editor).getByRole('button', { name: 'Write with AI' }).last().click();
      await button(editor, 'Shorten').click();
      await button(editor, 'Use it').click();
      await blockAt(editor, rich).getByText('Baked before sunrise.').waitFor();
      await shot(editor, 'canvas-rich');
      await editor.keyboard.press('Escape');

      // The page, in the tab beside it.
      await openEditor(editor, base, home.id, '#design');
      await editor.getByRole('tab', { name: 'AI' }).click();
      await editor.getByLabel('Ask AI').fill('Make the heading shorter');
      await button(editor, 'Send').click();
      await canvasOf(editor).getByRole('heading', { name: 'Bread, early' }).waitFor();
      await shot(editor, 'page-proposal');
      seen.note = await editor.locator('.ai-proposal > p').first().innerText();
      await editor.locator('.ai-proposal').getByRole('button', { name: 'Keep' }).click();
      await editor.locator('.ai-proposal').waitFor({ state: 'detached' });

      // What changed, for whoever approves it.
      await button(editor, 'Publish').click();
      const panel = editor.getByRole('dialog');
      await panel.locator('.editorial-review > summary').click();
      await button(editor, 'Summarize the changes with AI').click();
      await button(editor, 'Use it').click();
      await shot(editor, 'summary');
      seen.summary = await panel.locator('.editorial-review textarea').inputValue();
      seen.told = model.seen.at(-1)!.includes('+') && model.seen.at(-1)!.includes('Bread, early');
      editor.once('dialog', (question) => void question.accept());

      // A page, with one mistake that the model puts right.
      await editor.goto(`${base}/editor/?tab=Pages`);
      await button(editor, 'New page').click();
      await shot(editor, 'new-page');
      await button(editor, 'Describe the page, and AI drafts it').click();
      await editor.getByLabel('What is the page for, and what must be on it?').fill('Workshops for baking');
      const asked = model.seen.length;
      await button(editor, 'Draft it').click();
      await button(editor, 'Open it').waitFor();
      await shot(editor, 'page-done');
      seen.asked = model.seen.length - asked;
      const count = async () => (await call<{ pages: unknown[] }>(editor, 'GET', '/api/editor/pages')).pages.length;
      const made = await count();
      await button(editor, 'Discard').click();
      await button(editor, 'Draft it').waitFor();
      seen.discarded = made - (await count());
      await button(editor, 'Draft it').click();
      await button(editor, 'Open it').click();
      await canvasOf(editor).getByRole('heading', { name: 'Learn to bake bread' }).waitFor();
      await shot(editor, 'page-open');

      // A picture.
      await send(editor, await photo(editor, 'field.png', 120));
      await editor.goto(`${base}/editor/?tab=Media`);
      await editor.getByRole('button', { name: /field/ }).first().click();
      await button(editor, 'Describe it with AI').click();
      await button(editor, 'Use it').click();
      seen.picture = await editor.getByRole('textbox', { name: 'Describe the picture' }).inputValue();
      await shot(editor, 'picture');
      return seen;
    }, ['--ai-test-base-url', model.base]);
  } finally {
    await model.stop();
  }
}
