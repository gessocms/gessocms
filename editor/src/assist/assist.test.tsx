// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { ask as open } from './Assist';
import { AskAi } from './offer';
import { NoAnswer, talk, usedText } from './talk';

const MONTH = { asked: 2, read: 2000, written: 500 };
let sent: { url: string; body: Record<string, unknown> }[];

/** An answer whose lines come in pieces that end anywhere. */
function answers(...lines: object[]) {
  const bytes = new TextEncoder().encode(lines.map((line) => JSON.stringify(line) + '\n').join(''));
  vi.stubGlobal('fetch', async (url: string, init: RequestInit) => {
    sent.push({ url, body: JSON.parse(String(init.body)) as Record<string, unknown> });
    return new Response(new ReadableStream({
      start(to) {
        for (let i = 0; i < bytes.length; i += 5) to.enqueue(bytes.slice(i, i + 5));
        to.close();
      },
    }));
  });
}
const settle = () => act(async () => { await new Promise((done) => setTimeout(done, 20)); });
const press = async (name: string) => {
  const button = [...document.querySelectorAll('button')].find((one) => one.textContent === name)!;
  await act(async () => button.click());
  await settle();
};

beforeEach(() => {
  sent = [];
  // jsdom has no modal dialogs.
  HTMLDialogElement.prototype.showModal ??= function () { this.open = true; };
  HTMLDialogElement.prototype.close ??= function () { this.open = false; };
  vi.stubGlobal('__gesso', { ai: true, store: { getState: () => ({ page: { siteId: 'one' } }) } });
});
afterEach(() => {
  document.body.replaceChildren();
  vi.unstubAllGlobals();
});

it('reads the words as they come, starts over with the second answer, and tells the use', async () => {
  answers({ text: 'Grü' }, { text: 'ße' }, { again: 'too long' }, { text: 'Hallo' }, { done: { text: 'Hallo' }, used: { read: 10, written: 2, month: MONTH } });
  const heard: string[] = [];
  const { done, used } = await talk('one', { do: 'text' }, { signal: new AbortController().signal, text: (piece) => heard.push(piece), again: () => heard.push('|') });
  expect(heard.join('')).toBe('Grüße|Hallo');
  expect(done).toEqual({ text: 'Hallo' });
  expect(usedText(used!)).toBe('This answer took 12 tokens, the unit that your provider charges by. 2,500 this month, in 2 questions.');
});

it('says why there is no answer, also when the connection breaks off', async () => {
  const listening = { signal: new AbortController().signal, text: () => {}, again: () => {} };
  answers({ text: 'Hal' }, { error: { code: 'key', message: 'The key was refused.' }, used: { read: 1, written: 0, month: MONTH } });
  await expect(talk('one', {}, listening)).rejects.toMatchObject({ message: 'The key was refused.', code: 'key', used: { read: 1 } });
  answers({ text: 'Hal' });
  const broken = await talk('one', {}, listening).catch((cause: unknown) => cause);
  expect(broken).toBeInstanceOf(NoAnswer);
  expect((broken as Error).message).toContain('Nothing was changed');
});

it('offers nothing without a key', async () => {
  const box = document.body.appendChild(document.createElement('div'));
  const show = () => act(async () => render(<AskAi want={() => ({ what: 'page' })}>Help</AskAi>, box));
  await show();
  expect(box.textContent).toBe('Help');
  render(null, box);
  globalThis.__gesso!.ai = false;
  await show();
  expect(box.textContent).toBe('');
});

it('puts a plain text in the place of another, as it was written', async () => {
  answers({ done: { text: 'Say <b> twice' } });
  const taken = open({ what: 'text', form: 'line', text: 'A long heading', about: 'Home' });
  await settle();
  await press('Shorten');
  expect(sent[0]).toEqual({ url: '/api/editor/sites/one/ai/ask', body: { do: 'text', how: 'shorten', form: 'line', text: 'A long heading', about: 'Home' } });
  expect(document.querySelector('.assist-answer')!.textContent).toBe('Say <b> twice');
  await press('Use it');
  expect(await taken).toEqual({ text: 'Say <b> twice', added: false });
  expect(document.querySelector('dialog')).toBeNull();
});

it('asks for words first when there is no text yet, and changes nothing when it is closed', async () => {
  answers({ done: { html: '<p>New</p>' } });
  const taken = open({ what: 'text', text: '<p></p>' });
  await settle();
  expect(document.querySelector('.assist-ways')).toBeNull();
  const field = document.querySelector('textarea')!;
  field.value = 'About bread';
  await act(async () => void field.dispatchEvent(new Event('input', { bubbles: true })));
  await act(async () => document.querySelector('form')!.requestSubmit());
  await settle();
  expect(sent[0].body).toMatchObject({ how: 'write', prompt: 'About bread' });
  await act(async () => document.querySelector<HTMLElement>('[aria-label="Close dialog"]')!.click());
  expect(await taken).toBeUndefined();
});
