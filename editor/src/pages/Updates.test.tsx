// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { expect, it, vi } from 'vitest';
import '../state';
import { NewVersion, Updates } from './Host';

const off = { on: false, maySwitch: true, feed: 'https://github.example/releases.atom', version: '0.3.0', newest: null, problem: null, news: null };

async function show(answers: object[]) {
  const sent: unknown[] = [];
  let at = 0;
  vi.stubGlobal('fetch', async (_: string, init?: RequestInit) => {
    if (init?.method === 'PUT') sent.push(JSON.parse(init.body as string));
    return Response.json(answers[Math.min(at++, answers.length - 1)]);
  });
  const host = document.body.appendChild(document.createElement('div'));
  await act(() => render(<Updates />, host));
  await vi.waitFor(() => expect(host.querySelector('input')).toBeTruthy());
  return { host, sent, box: host.querySelector('input')! };
}

it('is off until somebody switches it on, and then says what was found', async () => {
  const read = { newer: null, security: false, readAt: 1000 };
  const { host, sent, box } = await show([off, { ...off, on: true, news: read }]);
  expect(box.checked).toBe(false);
  expect(host.textContent).toContain('This is version 0.3.0.');
  expect(host.querySelector('a')!.href).toBe(off.feed);
  expect(host.querySelector('[role=status]')!.textContent).toBe('');
  await act(async () => box.click());
  await vi.waitFor(() => expect(host.textContent).toContain('There is no release of Gesso yet.'));
  expect(sent).toEqual([{ on: true }]);
});

it('says a fix, the newest version, and that nobody answered', async () => {
  const said = async (more: object) => (await show([{ ...off, on: true, ...more }])).host.querySelector('[role=status]')!.textContent;
  expect(await said({ newest: '0.3.1', news: { newer: '0.3.1', security: true, readAt: 1000 } })).toContain('It fixes a security problem');
  expect(await said({ newest: '0.3.0', news: { newer: null, security: false, readAt: 1000 } })).toContain('You have the newest version.');
  const silent = await said({ problem: 'unreachable', news: { newer: null, security: false, readAt: null } });
  expect(silent).toContain('GitHub gave no list');
  expect(silent).not.toContain('newest version');
  expect(await said({ problem: 'missing', news: { newer: null, security: false, readAt: null } })).toContain('There is no release of Gesso yet.');
});

it('is for owners to switch', async () => {
  const { host, box } = await show([{ ...off, maySwitch: false }]);
  expect(box.disabled).toBe(true);
  expect(host.textContent).toContain('Only an owner can switch this on or off.');
});

it('stands on Home when a newer one is out', () => {
  const host = document.createElement('div');
  render(<NewVersion news={{ newer: '0.4.0', security: false }} />, host);
  expect(host.textContent).toBe('Gesso 0.4.0 is out.How to update');
});
