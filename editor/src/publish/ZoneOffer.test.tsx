// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { expect, it, vi } from 'vitest';
import '../state';
import { HERE } from '../collections/zones';
import { siteZone } from './siteZone';
import { ZoneOffer } from './ZoneOffer';

it('asks for the time zone until an owner answers', async () => {
  globalThis.__gesso!.permissions = ['manageSettings'];
  const sent: unknown[] = [];
  let fine = false;
  vi.stubGlobal('fetch', async (_: string, init: RequestInit) => {
    const body = JSON.parse(init.body as string) as { timeZone: string };
    sent.push(body);
    return fine ? Response.json({ id: 's', timeZone: body.timeZone }) : Response.json({ message: 'Try later.' }, { status: 500 });
  });
  const answered = vi.fn(), host = document.createElement('div');
  await act(() => render(<ZoneOffer siteId="s" answered={answered} />, host));
  expect(host.textContent).toContain('Visitors read days and times in UTC now.');
  const [mine, utc] = [...host.querySelectorAll('button')];
  await act(async () => mine!.click());
  await vi.waitFor(() => expect(host.querySelector('[role=alert]')).not.toBeNull());
  expect(answered).not.toHaveBeenCalled();
  fine = true;
  await vi.waitFor(() => expect(utc!.disabled).toBe(false));
  await act(async () => utc!.click());
  await vi.waitFor(() => expect(answered).toHaveBeenCalled());
  expect(sent).toEqual([{ timeZone: HERE }, { timeZone: 'UTC' }]);
  expect(siteZone()).toBe('UTC');
  vi.unstubAllGlobals();
});
