// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { Backups } from './Backups';
import { Restore } from './Restore';

const row = { id: 'gesso-1700000000000', filename: 'gesso.tar.gz', bytes: 2048, createdAt: 1_700_000_000_000, withKey: false, lost: 0, lostNames: [] as string[] };
const report = {
  id: 'r1', site: 'Studio', createdAt: row.createdAt, people: 2, files: 3, bytes: 4096, from: null, passkeysWork: true, passkeys: 0,
  key: 'here', twoFactor: 0, lost: 0, lostNames: [], messages: 0, owners: [{ id: 'u1', name: 'Olga', email: 'olga@studio.test', password: true, twoFactor: false }],
};
const nightly = { on: true, held: false, problem: null as string | null, bytes: 0 };
const list = { backups: [row], nightly, keep: 20, run: 'one', problem: null, restore: { stop: 'Stop it.', command: 'gesso restore', dataDir: './data' } };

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

it('says how the backups of the night are, and deletes them only once they are off, with a proof', async () => {
  const say = (now: object) => () => Response.json({ ...nightly, bytes: 5 << 20, ...now });
  const rows = [{ ...row, id: 'gesso-1700000000001-nightly', nightly: true }];
  answers['GET /api/editor/backups'] = () => Response.json({ ...list, backups: rows, nightly: { ...nightly, bytes: 5 << 20, problem: 'space' } });
  answers['PUT /api/editor/backups/nightly'] = say({ on: false });
  answers['POST /api/editor/backups/nightly/delete'] = say({ on: false, bytes: 0 });
  await act(() => render(<Backups />, box));
  await settle();
  await vi.waitFor(() => expect(box.textContent).toContain('At night, by itself'));
  expect(box.textContent).toContain('made by itself');
  expect(box.textContent).toContain('the disk of the server is nearly full');
  expect(box.textContent).toContain('keep it on another computer');
  expect(box.textContent).not.toContain('this server keeps');
  expect(box.textContent).not.toContain('Delete the nightly backups');
  await act(async () => box.querySelector<HTMLInputElement>('.check input')!.click());
  await settle();
  expect(calls.find((c) => c.call === 'PUT /api/editor/backups/nightly')!.body).toEqual({ on: false });
  expect(box.textContent).not.toContain('nearly full');
  await click('Delete the nightly backups…');
  await ask('secret');
  expect(calls.find((c) => c.call === 'POST /api/editor/backups/nightly/delete')!.body).toEqual({ currentPassword: 'secret' });
  expect(document.querySelector('dialog')).toBeNull();
  expect(box.textContent).not.toContain('Delete the nightly backups');
});

it('names the messages of visitors that a restore removes, and pictures that are lost', async () => {
  answers['POST /api/editor/backups/restore/look'] = () => Response.json({ ...report, messages: 1, lost: 2, lostNames: ['tulips.jpg', 'roses.jpg'] });
  await act(() => render(<Restore from={row} close={() => {}} />, box));
  await settle();
  const said = document.querySelector('dialog')!.textContent!;
  expect(said).toContain('One message from a visitor that came since then goes too.');
  expect(said).toContain('2 pictures and files of this backup are missing or damaged: tulips.jpg, roses.jpg.');
});

it('says beside a backup and before a restore that the pictures are not in it, or which are missing', async () => {
  const night = { ...row, id: 'gesso-1700000000001-nightly', nightly: true };
  const rows = [{ ...night, databaseOnly: true }, { ...row, lost: 7, lostNames: ['tulips.jpg'] }];
  answers['GET /api/editor/backups'] = () => Response.json({ ...list, backups: rows, nightly: { ...nightly, bytes: null, withoutPictures: true } });
  answers['POST /api/editor/backups/restore/look'] = () => Response.json({ ...report, files: 0, databaseOnly: true });
  await act(() => render(<Backups />, box));
  await settle();
  const said = [...box.querySelectorAll('tbody tr')].map((tr) => tr.textContent);
  expect(said[0]).toContain('made by itself, without the pictures');
  expect(said[1]).toContain('7 pictures and files of this backup are missing or damaged: tulips.jpg ….');
  await vi.waitFor(() => expect(box.textContent).toContain('The pictures are not in these backups.'));
  // Where the server cannot tell their size, it says none.
  expect(box.textContent).not.toContain('extra space');
  await act(() => render(<Restore from={night} close={() => {}} />, box));
  await settle();
  const asks = document.querySelector('dialog')!.textContent!;
  expect(asks).toContain('those in your library stay as they are');
  expect(asks).not.toContain('The whole site goes back');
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
