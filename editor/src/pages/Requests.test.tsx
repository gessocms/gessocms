// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { RequestView } from './requestLogic';
import { RequestDialog } from './Requests';

const asked: RequestView = {
  id: 'r', siteId: 's', kind: 'item.update', targetId: 'i', title: 'Change "Soup" in Posts', status: 'pending', message: '', note: '',
  requestedBy: 'Cora', requestedAt: 1, reviewedBy: null, reviewedAt: null, digest: 'd', moreChanges: 0, outdated: false,
  changes: [{ path: 'data.excerpt', before: '', after: 'With leeks' }], waiting: [{ name: 'Ana', agent: false, edits: 2, at: 1 }],
  canApprove: true, conflict: null, canDecline: true, canWithdraw: false,
};
let host: HTMLElement;
beforeEach(() => {
  HTMLDialogElement.prototype.showModal ??= () => {};
  HTMLDialogElement.prototype.close ??= () => {};
  host = document.body.appendChild(document.createElement('div'));
});
afterEach(() => {
  render(null, host);
  host.remove();
  vi.unstubAllGlobals();
});

it('names whose text goes online with a request, beside whoever asks', async () => {
  vi.stubGlobal('fetch', async () => Response.json(asked));
  await act(async () => render(<RequestDialog id="r" close={() => {}} decided={() => {}} />, host));
  await vi.waitFor(() => expect(document.body.textContent).toContain('Cora'));
  expect(document.body.textContent).toContain('Also goes online: 2 changes by Ana.');
});
