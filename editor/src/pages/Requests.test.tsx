// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { RequestView } from './requestLogic';
import { RequestDialog } from './Requests';

const ask = vi.hoisted(() => vi.fn());
vi.mock('./ApprovalDialog', () => ({ askForApproval: ask }));

const asked: RequestView = {
  id: 'r', siteId: 's', kind: 'item.update', targetId: 'i', title: 'Change "Soup" in Posts', status: 'pending', message: '', note: '',
  requestedBy: 'Cora', requestedAt: 1, reviewedBy: null, reviewedAt: null, digest: 'd', moreChanges: 0, outdated: false,
  changes: [{ path: 'data.excerpt', before: '', after: 'With leeks' }], waiting: [{ name: 'Ana', agent: false, edits: 2, at: 1 }], replaces: [],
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
  expect(document.body.textContent).toContain('Also goes online: changes by Ana.');
});

it('shows the unpublished text of a colleague that a request would replace', async () => {
  const by = [{ name: 'Ana', agent: false, edits: 1, at: 1 }];
  vi.stubGlobal('fetch', async () => Response.json({ ...asked, waiting: [], replaces: [{ path: 'data.excerpt', text: 'Only on Fridays', by }] }));
  await act(async () => render(<RequestDialog id="r" close={() => {}} decided={() => {}} />, host));
  await vi.waitFor(() => expect(document.querySelector('.request-replaces')).not.toBeNull());
  const said = document.querySelector('.request-replaces')!;
  expect(said.querySelector('p')!.textContent).toBe('Replaces unpublished text: excerpt, changes by Ana.');
  expect(said.querySelector('blockquote')!.textContent).toBe('Only on Fridays');
});

const button = (name: string) => [...document.querySelectorAll('button')].find((one) => one.textContent === name)!;
const open = async (view: Partial<RequestView>, close = () => {}) => {
  const sent: unknown[] = [];
  vi.stubGlobal('fetch', async (_: string, init?: RequestInit) => {
    if (init?.method === 'POST') sent.push(JSON.parse(init.body as string));
    return Response.json({ ...asked, waiting: [], ...view });
  });
  await act(async () => render(<RequestDialog id="r" close={close} decided={() => {}} />, host));
  await vi.waitFor(() => expect(document.body.textContent).toContain('Cora'));
  return sent;
};

it('shows a change for many locations the way whoever sent it saw it', async () => {
  await open({
    kind: 'location.change', dueOn: '2027-01-08', asked: [{ id: 'ana', name: 'Ana' }], changes: [{ path: 'puts.value', before: null, after: '+1 555 7777' }],
    look: {
      of: 12, names: ['Austin', 'Boston'], own: [{ id: 'l1', name: 'Austin', value: '+1 555 0001' }], own_count: 1, keeps: true, show: [], unknown: [], lacks: [], page: null, nowhere: false,
      field: { id: 'f', key: 'phone', name: 'Phone', type: 'text', required: false, position: 0, help: '', options: {} } as never,
      change: { act: { does: 'field', field: 'phone', value: '+1 555 7777', mode: 'keep' }, where: { how: 'except', names: ['Texas'] }, few: null, from: '2027-02-01T09:00', until: null },
      frames: [{ name: 'Austin', src: '/api/editor/reviews/r/look/l1' }, { name: 'Boston', src: '/api/editor/reviews/r/look/l2' }],
    },
  });
  const text = document.body.textContent!;
  for (const part of ['Asked: Ana', '+1 555 7777', 'All locations except Texas', '12 locations', 'Austin: +1 555 0001']) expect(text).toContain(part);
  // The same twice says less, so there is no table of what is new altogether.
  expect(document.querySelector('.request-dialog table')).toBeNull();
  const frame = () => document.querySelector<HTMLIFrameElement>('.request-dialog iframe')!.getAttribute('src');
  expect(frame()).toContain('/look/l1');
  await act(async () => button('Boston').click());
  expect(frame()).toContain('/look/l2');
});

it('asks for changes only with a word about what should change', async () => {
  const sent = await open({});
  await act(async () => button('Ask for changes').click());
  expect(sent).toEqual([]);
  expect(document.body.textContent).toContain('Write what should change.');
  const note = document.querySelector('textarea')!;
  await act(async () => { note.value = 'The price is old'; note.dispatchEvent(new InputEvent('input', { bubbles: true })); });
  await act(async () => button('Ask for changes').click());
  await vi.waitFor(() => expect(sent).toEqual([{ action: 'decline', digest: 'd', note: 'The price is old' }]));
});

it('offers whoever asked to correct it, to send it again or to leave it', async () => {
  const change = { endAt: '2027-02-01T09:00:00Z', known: null };
  const sent = await open({ kind: 'item.end', status: 'declined', cameBack: true, canApprove: false, canDecline: false, note: 'A week later, please', change });
  expect(document.querySelector('.confirm-actions a')!.getAttribute('href')).toBe('?item=i');
  await act(async () => button('Send it again as it is').click());
  await vi.waitFor(() => expect(ask).toHaveBeenCalled());
  expect(ask.mock.calls[0][0]).toMatchObject({ siteId: 's', kind: 'item.end', targetId: 'i', change, corrects: 'r' });
  await act(async () => button('Leave it').click());
  await vi.waitFor(() => expect(sent).toEqual([{ action: 'leave', digest: 'd', note: '' }]));
});

it('lets whoever asked leave one of the older kinds, which cannot be sent again as it is', async () => {
  const sent = await open({ kind: 'page.trash', status: 'declined', cameBack: true, canApprove: false, canDecline: false, note: 'Keep it' });
  expect(button('Send it again as it is')).toBeUndefined();
  expect(document.body.textContent).not.toContain('send it again');
  await act(async () => button('Leave it').click());
  await vi.waitFor(() => expect(sent).toEqual([{ action: 'leave', digest: 'd', note: '' }]));
});

it('names the values that are lost with a new kind of a field', async () => {
  await open({ kind: 'field.update', changes: [{ path: 'type', before: 'text', after: 'number' }], look: { loss: { lost: 3, examples: [{ title: 'Soup', value: 'very big' }] } } });
  for (const part of ['Values that would be lost: 3', 'Soup: very big', 'And 2 more.']) expect(document.body.textContent).toContain(part);
});

it('leads back to the form with all that was sent for a change at locations', async () => {
  await open({ kind: 'location.change', status: 'declined', cameBack: true, canApprove: false, canDecline: false, change: { title: 'Phone' } });
  const link = document.querySelector('.confirm-actions a')!;
  expect([link.textContent, link.getAttribute('href')]).toEqual(['Correct it', '?tab=Locations&view=changes&correct=r']);
});

it('shows the picture that the words are for, and says why somebody cannot approve them', async () => {
  const mine = { kind: 'media.describe', canApprove: false, conflict: 'edited', look: { picture: '/media/a.png' } } as const;
  await open(mine);
  expect(document.querySelector('.request-picture')!.getAttribute('src')).toBe('/media/a.png');
  expect(document.body.textContent).toContain('You wrote in what would go online');
  render(null, host);
  await open({ ...mine, nobodyElse: true });
  expect(document.body.textContent).toContain('Nobody else can approve it. An owner can');
});

it('sends one back that is about something else by now, without a word about it', async () => {
  const sent = await open({ outdated: true });
  expect(button('Approve and apply')).toBeUndefined();
  await act(async () => button('Send it back').click());
  await vi.waitFor(() => expect(sent).toEqual([{ action: 'decline', digest: 'd', note: '' }]));
  render(null, host);
  // Whoever sent it can do so again right away.
  await open({ outdated: true, canApprove: false, canDecline: false, canWithdraw: true, change: { data: {} } });
  expect(button('Send it again as it is')).toBeDefined();
  expect(button('Leave it')).toBeUndefined();
});
