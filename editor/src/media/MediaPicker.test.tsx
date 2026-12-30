// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { MediaItem } from './api';
import { MediaPicker } from './MediaPicker';

const H = 'b'.repeat(64);
const file: MediaItem = {
  id: H, kind: 'document', mime: 'application/pdf', bytes: 2048, name: 'Menu.pdf', alt: '', width: 0, height: 0,
  durationMs: null, src: `/media/${H}.pdf`, variants: [], captions: [], createdAt: 1,
};
const limits = { image: 1, video: 1, audio: 1, document: 1 };
const answer = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status });
let box: HTMLElement;
const settle = () => act(() => new Promise<void>((done) => setTimeout(done, 30)));
const pressed = () => box.querySelector('.media-grid [aria-pressed=true]')?.getAttribute('aria-label');

beforeEach(() => { box = document.body.appendChild(document.createElement('div')); });
afterEach(() => {
  render(null, box);
  box.remove();
  vi.unstubAllGlobals();
  history.replaceState(null, '', '/');
});

it('opens the file of its address, also one that the list has not reached, and takes it out again', async () => {
  vi.stubGlobal('fetch', vi.fn((url: string) => Promise.resolve(url.endsWith('/media/' + H) ? answer(file) : answer({ items: [], next: null, limits, pages: [], elsewhere: [], versions: 0 }))));
  history.replaceState(null, '', '/?tab=Media&file=' + H);
  await act(() => render(<MediaPicker inline onClose={() => {}} />, box));
  await settle();
  expect(pressed()).toBe('Menu.pdf');
  expect(location.search).toBe('?tab=Media&file=' + H);
  const search = box.querySelector<HTMLInputElement>('input[type=search]')!;
  await act(() => { search.value = 'x'; search.dispatchEvent(new Event('input', { bubbles: true })); });
  expect(location.search).toBe('?tab=Media');
});

it('says when that file is gone', async () => {
  vi.stubGlobal('fetch', vi.fn((url: string) => Promise.resolve(url.endsWith('/media/' + H) ? answer({}, 404) : answer({ items: [], next: null, limits }))));
  history.replaceState(null, '', '/?tab=Media&file=' + H);
  await act(() => render(<MediaPicker inline onClose={() => {}} />, box));
  await settle();
  expect(box.querySelector('[role=alert]')?.textContent).toBe('This file is not in the library any more.');
});

it('hides the upload control when the server takes no files', async () => {
  vi.stubGlobal('fetch', vi.fn(() => Promise.resolve(answer({ items: [file], next: null, limits: { image: 0, video: 0, audio: 0, document: 0 } }))));
  vi.stubGlobal('__gesso', { permissions: ['edit'] });
  await act(() => render(<MediaPicker inline onClose={() => {}} />, box));
  await settle();
  expect(box.querySelector('input[type=file]')).toBeNull();
  expect(box.querySelector('.media-upload')).toBeNull();
  expect(box.textContent).toContain('Choose one from the library');
});

it('stays open when only the file chooser of the device is closed', async () => {
  vi.stubGlobal('fetch', vi.fn(() => Promise.resolve(answer({ items: [], next: null, limits }))));
  const onClose = vi.fn();
  vi.stubGlobal('__gesso', { permissions: ['edit'] });
  HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) { this.open = true; };
  HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) { this.open = false; this.dispatchEvent(new Event('close')); };
  await act(() => render(<MediaPicker onClose={onClose} />, box));
  await settle();
  const cancel = (from: Element) => act(() => { from.dispatchEvent(new Event('cancel', { bubbles: true, cancelable: true })); });
  await cancel(box.querySelector('input[type=file]')!);
  expect(onClose).not.toHaveBeenCalled();
  await cancel(box.querySelector('dialog')!);
  expect(onClose).toHaveBeenCalled();
});
