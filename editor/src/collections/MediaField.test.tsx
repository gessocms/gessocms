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
  expect(box.textContent).not.toContain('Describe');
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
  expect(button('Choose a picture for Brochure')).not.toBeNull();
  await show({ anyKind: true, value: [H] });
  expect(box.textContent).toContain('Missing file');
  await show({ value: [H], files: new Map([[H, picture]]) });
  expect(box.querySelector('img')?.getAttribute('src')).toBe(picture.src);
  expect(box.textContent).toContain('Describe the picture');
});

it('refuses what the field cannot hold', async () => {
  await show({});
  await drop(new File(['x'], 'menu.pdf', { type: 'application/pdf' }));
  expect(box.querySelector('[role="alert"]')?.textContent).toBe('Only pictures can be added here.');
  await show({ anyKind: true });
  await drop(new File(['x'], 'tool.exe', { type: 'application/x-msdownload' }));
  expect(box.querySelector('[role="alert"]')?.textContent).toMatch(/does not take/);
});

const pictures = ['a', 'b', 'c'].map((name, i): MediaItem => ({ ...picture, id: String(i).repeat(64), name: name + '.png', alt: name }));
const gallery = (onChange: (ids: string[]) => void) =>
  show({ several: true, value: pictures.map((p) => p.id), files: new Map(pictures.map((p) => [p.id, p])), onChange });

it('puts the pictures of a gallery in order with the arrow keys', async () => {
  const onChange = vi.fn();
  await gallery(onChange);
  const handle = button('Move b.png, 2 of 3')!;
  const press = (key: string) => act(() => void handle.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true })));
  await press('ArrowRight');
  expect(onChange).toHaveBeenLastCalledWith([pictures[0].id, pictures[2].id, pictures[1].id]);
  expect(box.querySelector('[role=status]')?.textContent).toBe('b.png is now 3 of 3.');
  await press('Home');
  expect(onChange).toHaveBeenLastCalledWith([pictures[1].id, pictures[0].id, pictures[2].id]);
  await act(() => button('Move a.png back')!.click());
  expect(onChange).toHaveBeenLastCalledWith([pictures[1].id, pictures[0].id, pictures[2].id]);
});

it('puts a picture where it is dropped', async () => {
  const onChange = vi.fn();
  await gallery(onChange);
  const tiles = [...box.querySelectorAll('li')];
  // Two in the first line, one below.
  tiles.forEach((tile, i) => { tile.getBoundingClientRect = () => new DOMRect((i % 2) * 100, i < 2 ? 0 : 100, 100, 100); });
  const handle = button('Move a.png, 1 of 3')!;
  handle.setPointerCapture = () => {};
  const send = (type: string, clientX = 0, clientY = 0) =>
    act(() => void handle.dispatchEvent(Object.assign(new MouseEvent(type, { bubbles: true, cancelable: true, clientX, clientY }), { pointerId: 1 })));
  await send('pointerdown', 50, 50);
  await send('pointermove', 60, 140);
  expect(tiles[2].className).toBe('drop-below');
  await send('pointerup');
  expect(onChange).toHaveBeenCalledWith([pictures[1].id, pictures[2].id, pictures[0].id]);
});

it('takes the description of a picture where it is missing', async () => {
  const learn = vi.fn();
  const saved = { ...picture, alt: 'An oak' };
  const fetched = vi.fn(async (_url: string, _init: RequestInit) => Response.json(saved));
  vi.stubGlobal('fetch', fetched);
  await show({ value: [H], files: new Map([[H, picture]]), learn });
  await act(() => button('Describe the picture oak.png')!.click());
  const input = box.querySelector('input')!;
  await act(() => { input.value = ' An oak '; input.dispatchEvent(new Event('input', { bubbles: true })); });
  await act(async () => { input.dispatchEvent(new FocusEvent('blur')); await new Promise((done) => setTimeout(done)); });
  expect(JSON.parse(String(fetched.mock.calls[0][1].body))).toEqual({ alt: 'An oak' });
  expect(learn).toHaveBeenCalledWith(saved);
  vi.unstubAllGlobals();
});
