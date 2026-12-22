// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, expect, it, vi } from 'vitest';
import type { MediaItem } from './api';
import { FileField, type FileFieldProps } from './FileField';
import { refusal } from './uploads';

const H = 'b'.repeat(64);
const file: MediaItem = {
  id: H, kind: 'document', mime: 'application/pdf', bytes: 2048, name: 'Menu.pdf', alt: '', width: 0, height: 0,
  durationMs: null, src: `/media/${H}.pdf`, variants: [], captions: [], createdAt: 1,
};

let box: HTMLElement;
async function show(props: Partial<FileFieldProps>) {
  box = document.body.appendChild(document.createElement('div'));
  await act(() => render(<FileField label="Brochure" value={null} onChange={() => {}} {...props} />, box));
  await act(async () => { await new Promise((done) => setTimeout(done)); });
}
const answer = (status: number, body: unknown) => {
  const get = vi.fn((_url: string) => Promise.resolve(new Response(JSON.stringify(body), { status })));
  vi.stubGlobal('fetch', get);
  return get;
};
const button = (name: string) => box.querySelector<HTMLButtonElement>(`button[aria-label="${name}"]`);

afterEach(() => {
  render(null, box);
  box.remove();
  vi.unstubAllGlobals();
});

it('names the chosen file and takes it away again', async () => {
  const get = answer(200, file);
  const onChange = vi.fn();
  await show({ value: H, onChange });
  expect(get.mock.calls[0]?.[0]).toBe(`/api/editor/media/${H}`);
  expect(box.textContent).toContain('Menu.pdf');
  expect(box.textContent).toContain('PDF · 2\u00a0KB');
  expect(box.querySelector('a')?.getAttribute('href')).toBe(file.src);
  await act(() => button('Remove: Brochure')!.click());
  expect(onChange).toHaveBeenCalledWith(null);
});

it('says when there is no file, and when it is gone', async () => {
  const get = answer(404, {});
  await show({});
  expect(box.textContent).toContain('No file chosen');
  expect(button('Remove: Brochure')).toBeNull();
  expect(get).not.toHaveBeenCalled();
  render(null, box);
  await show({ value: H });
  expect(box.textContent).toContain('no longer in the library');
  expect(button('Replace: Brochure')).not.toBeNull();
});

it('offers another try when the server does not answer, and shows the error of the form', async () => {
  answer(500, {});
  await show({ value: H, error: 'Choose a file.' });
  expect(box.querySelector('[role="alert"]')?.textContent).toContain('Try again');
  const group = box.querySelector('[role="group"]')!;
  expect(document.getElementById(group.getAttribute('aria-describedby')!)?.textContent).toBe('Choose a file.');
  answer(200, file);
  await act(() => [...box.querySelectorAll('button')].find((b) => b.textContent === 'Try again')!.click());
  await act(async () => { await new Promise((done) => setTimeout(done)); });
  expect(box.textContent).toContain('Menu.pdf');
});

it('refuses a file before sending it when the server would', () => {
  const limits = { image: 10, document: 20, audio: 30, video: 30 };
  const made = (name: string, type: string, size: number) => new File([new Uint8Array(size)], name, { type });
  expect(refusal(made('a.png', 'image/png', 10), limits)).toBe('');
  expect(refusal(made('a.png', 'image/png', 11), limits)).toMatch(/limit/);
  expect(refusal(made('a.pdf', 'application/pdf', 11), limits)).toBe('');
  expect(refusal(made('a.pdf', 'application/pdf', 0), limits)).toMatch(/empty/);
  expect(refusal(made('a.exe', 'application/x-msdownload', 5), limits)).toMatch(/does not take/);
});
