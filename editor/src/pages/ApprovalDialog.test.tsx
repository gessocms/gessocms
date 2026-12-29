// @vitest-environment jsdom
import { render } from 'preact';
import { useState } from 'preact/hooks';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import '../state';
import { RequestError } from '../api/request';
import { Button, Dialog } from '../ui/controls';
import { withApproval, type Change } from './approvals';

let host: HTMLElement;
beforeEach(() => {
  HTMLDialogElement.prototype.showModal = function () { this.open = true; };
  HTMLDialogElement.prototype.close = function () { this.open = false; };
  globalThis.__gesso!.permissions = ['edit', 'publish'];
  host = document.body.appendChild(document.createElement('div'));
  vi.stubGlobal('fetch', async (_: string, init?: RequestInit) => Response.json(init?.method === 'POST' ? { id: 'r' } : { reviewers: [] }));
});
afterEach(() => {
  render(null, host);
  host.remove();
  vi.unstubAllGlobals();
  globalThis.__gesso!.permissions = [];
});

const named = (name: string) => [...document.querySelectorAll('button')].find((one) => one.textContent === name)!;
/** Focus and press it, as with the keyboard. */
const press = (name: string) => act(async () => { named(name).focus(); named(name).click(); });

/** A button that is off while it waits, like all that change something. */
function Ask({ name, sent }: { name: string; sent?: () => void }) {
  const [busy, wait] = useState(false);
  const change: Change = { siteId: 's', kind: 'item.end', targetId: 'i', sent };
  const go = async () => {
    wait(true);
    await withApproval('publish', change, () => Promise.reject(new RequestError('Approval is needed.', 409, 'approval_required')));
    wait(false);
  };
  return <Button disabled={busy} onClick={() => void go()}>{name}</Button>;
}

function InDialog() {
  const [open, show] = useState(false);
  return (
    <>
      <Button onClick={() => show(true)}>Open</Button>
      {open && <Dialog title="Form" onDismiss={() => show(false)}><Ask name="Save" sent={() => show(false)} /></Dialog>}
    </>
  );
}

async function send() {
  await vi.waitFor(() => expect(named('Send for review')).toBeDefined());
  await press('Send for review');
  await vi.waitFor(() => expect(document.querySelector('.approval-dialog [role=status]')).toBe(document.activeElement));
  expect(document.activeElement!.closest('dialog')!.getAttribute('aria-label')).toBe('Sent for review');
  await press('Done');
}

it('leads the keyboard into what was sent and back to the button that asked', async () => {
  const sent = vi.fn();
  await act(async () => render(<Ask name="Take offline" sent={sent} />, host));
  await press('Take offline');
  await send();
  expect(sent).toHaveBeenCalledOnce();
  await vi.waitFor(() => expect(document.activeElement).toBe(named('Take offline')));
});

it('leads it to what opened the form when that closes too', async () => {
  await act(async () => render(<InDialog />, host));
  await press('Open');
  await press('Save');
  await send();
  await vi.waitFor(() => expect(document.activeElement).toBe(named('Open')));
  expect(named('Save')).toBeUndefined();
});
