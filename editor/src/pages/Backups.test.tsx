// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { Backups } from './Backups';
import { Restore } from './Restore';

const row = { id: 'gesso-1700000000000', filename: 'gesso.tar.gz', bytes: 2048, createdAt: 1_700_000_000_000, withKey: false };
const report = {
  id: 'r1', site: 'Studio', createdAt: row.createdAt, people: 2, files: 3, bytes: 4096, from: null, passkeysWork: true, passkeys: 0,
  key: 'here', twoFactor: 0, owners: [{ id: 'u1', name: 'Olga', email: 'olga@studio.test', password: true, twoFactor: false }],
};
const list = { backups: [row], keep: 20, run: 'one', problem: null, restore: { stop: 'Stop it.', command: 'gesso restore', dataDir: './data' } };

let box: HTMLElement;
let calls: { call: string; body: unknown }[];
let answers: Record<string, () => Response>;
const click = (name: string) => act(async () => {
  [...document.querySelectorAll('button')].find((b) => (b.getAttribute('aria-label') ?? b.textContent) === name)!.click();
});
const settle = () => act(async () => { await vi.advanceTimersByTimeAsync(20); });

beforeEach(() => {
  vi.useFakeTimers();
  calls = [];
  answers = {
    'GET /api/editor/backups': () => Response.json(list),
    'POST /api/editor/backups/restore/look': () => Response.json(report),
    'POST /api/editor/backups/restore': () => Response.json({ resetKey: null, kept: 'b2', run: 'one' }, { status: 202 }),
  };
  vi.stubGlobal('__gesso', { permissions: [] });
  vi.stubGlobal('fetch', vi.fn(async (url: string, init?: RequestInit) => {
    const call = `${init?.method ?? 'GET'} ${url}`;
    calls.push({ call, body: typeof init?.body === 'string' ? JSON.parse(init.body) : null });
    return answers[call]?.() ?? Response.json({ enabled: true, passkeys: 0 });
  }));
  HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) { this.open = true; };
  HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) { this.open = false; };
  box = document.body.appendChild(document.createElement('div'));
});
afterEach(() => {
  render(null, box);
  box.remove();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

async function ask(password: string) {
  const field = document.querySelector<HTMLInputElement>('input[type=password]')!;
  await act(async () => {
    field.value = password;
    field.dispatchEvent(new Event('input', { bubbles: true }));
  });
  await act(async () => { field.closest('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })); });
  await settle();
}

it('offers each backup, a file and the command, and says what an empty server takes', async () => {
  await act(() => render(<Backups />, box));
  await settle();
  expect(box.querySelectorAll('button[aria-label^="Restore the backup from"]')).toHaveLength(1);
  expect(box.textContent).toContain('Restore from a file…');
  expect(box.textContent).toContain('A new, empty server takes a backup on its first screen');
  expect(box.textContent).not.toContain('damaged');
  expect(box.querySelector('details')!.textContent).toContain('gesso restore');
});

it('shows what is in a backup and what happens, and restores it only with a proof', async () => {
  const close = vi.fn();
  await act(() => render(<Restore from={row} close={close} />, box));
  await settle();
  expect(calls.map((c) => c.call)).toContain('POST /api/editor/backups/restore/look');
  expect(calls.some((c) => c.call === 'POST /api/editor/backups/restore')).toBe(false);
  const said = document.querySelector('dialog')!.textContent!;
  for (const part of ['Studio', '2 people', '3 files', 'Before that, Gesso makes a backup of the site as it is now', 'Everybody signs in again']) expect(said).toContain(part);
  await ask('secret');
  expect(calls.find((c) => c.call === 'POST /api/editor/backups/restore')!.body).toEqual({ id: 'r1', proof: { currentPassword: 'secret' } });
  expect(document.querySelector('[role=status]')!.textContent).toContain('The server starts again');
  await click('Cancel').catch(() => {});
  expect(close).not.toHaveBeenCalled();
});

it('says why when the server came back with the site as it was', async () => {
  await act(() => render(<Restore from={row} close={() => {}} />, box));
  await settle();
  await ask('secret');
  answers['GET /api/editor/backups'] = () => { throw new TypeError('away'); };
  await act(async () => { await vi.advanceTimersByTimeAsync(2000); });
  expect(document.querySelector('[role=status]')!.textContent).toContain('The server starts again');
  answers['GET /api/editor/backups'] = () => Response.json({ ...list, run: 'two', problem: 'The backup is damaged.' });
  await act(async () => { await vi.advanceTimersByTimeAsync(1000); });
  expect(document.querySelector('dialog')!.textContent).toContain('The backup is damaged.');
  expect(document.querySelector('dialog form')).not.toBeNull();
});

it('keeps the form when the password was wrong', async () => {
  answers['POST /api/editor/backups/restore'] = () => Response.json({ error: 'wrong', message: 'That password is not right.' }, { status: 401 });
  await act(() => render(<Restore from={row} close={() => {}} />, box));
  await settle();
  await ask('nope');
  await settle();
  expect(document.querySelector('dialog')!.textContent).toContain('The password or passkey is not right.');
  expect(document.querySelector('dialog form')).not.toBeNull();
});
