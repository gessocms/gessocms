// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { MediaItem } from '../media/api';
import { MediaField, type MediaFieldProps } from './MediaField';

vi.mock('../state/role', async (original) => ({ ...(await original<object>()), can: () => true }));

const H = 'b'.repeat(64);
const file: MediaItem = {
  id: H, kind: 'document', mime: 'application/pdf', bytes: 2048, name: 'Menu.pdf', alt: '', width: 0, height: 0,
  durationMs: null, src: `/media/${H}.pdf`, variants: [], captions: [], createdAt: 1,
};
const picture: MediaItem = { ...file, kind: 'image', mime: 'image/png', name: 'oak.png', src: `/media/${H}.png`, width: 4, height: 3 };

let box: HTMLElement;
const show = (props: Partial<MediaFieldProps>) =>
  act(() => render(<MediaField id="f" name="Brochure" value={[]} onChange={() => {}} files={new Map()} learn={() => {}} {...props} />, box));
const button = (name: string) => box.querySelector<HTMLButtonElement>(`button[aria-label="${name}"]`);
const drop = (dropped: File) => act(async () => {
  const event = Object.assign(new Event('drop', { bubbles: true, cancelable: true }), { dataTransfer: { files: [dropped], types: ['Files'] } });
  box.firstElementChild!.dispatchEvent(event);
  await new Promise((done) => setTimeout(done));
});

beforeEach(() => { box = document.body.appendChild(document.createElement('div')); });
afterEach(() => { render(null, box); box.remove(); });

it('names the chosen file, opens it and takes it away again', async () => {
  const onChange = vi.fn();
  await show({ anyKind: true, value: [H], files: new Map([[H, file]]), onChange });
  expect(box.textContent).toContain('Menu.pdf · PDF · 2\u00a0KB');
  expect(box.textContent).not.toContain('no alt text');
  expect(box.querySelector('img')).toBeNull();
  expect(box.querySelector('a')?.getAttribute('href')).toBe(file.src);
  expect(button('Change file for Brochure')).not.toBeNull();
  await act(() => button('Remove Menu.pdf')!.click());
  expect(onChange).toHaveBeenCalledWith([]);
});

it('asks for a file or for an image, and says when it is gone', async () => {
  await show({ anyKind: true });
  expect(button('Choose a file for Brochure')).not.toBeNull();
  await show({});
  expect(button('Choose an image for Brochure')).not.toBeNull();
  await show({ anyKind: true, value: [H] });
  expect(box.textContent).toContain('Missing file');
  await show({ value: [H], files: new Map([[H, picture]]) });
  expect(box.querySelector('img')?.getAttribute('src')).toBe(picture.src);
  expect(box.textContent).toContain('no alt text');
});

it('refuses what the field cannot hold', async () => {
  await show({});
  await drop(new File(['x'], 'menu.pdf', { type: 'application/pdf' }));
  expect(box.querySelector('[role="alert"]')?.textContent).toBe('Only images can be added here.');
  await show({ anyKind: true });
  await drop(new File(['x'], 'tool.exe', { type: 'application/x-msdownload' }));
  expect(box.querySelector('[role="alert"]')?.textContent).toMatch(/does not take/);
});
