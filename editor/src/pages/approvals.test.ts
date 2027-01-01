// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import '../state';
import { RequestError } from '../api/request';
import { approvalHint, isReady, reviewFirst } from './Approval';
import { bypassHeader, needsApproval, withApproval } from './approvals';
import { linesOf, requestHint, rowName, shown, type RequestView } from './requestLogic';

const ask = vi.hoisted(() => vi.fn());
vi.mock('./ApprovalDialog', () => ({ askForApproval: ask }));

const change = { siteId: 's', kind: 'page.trash', targetId: 'p' } as const;
const refusal = new RequestError('Approval is needed.', 409, 'approval_required');

describe('withApproval', () => {
  beforeEach(() => {
    globalThis.__gesso!.permissions = ['edit', 'delete'];
    ask.mockReset().mockResolvedValue(undefined);
  });
  afterEach(() => {
    globalThis.__gesso!.permissions = [];
  });

  it('makes the change directly when nothing stands in the way', async () => {
    expect(await withApproval('delete', change, async () => 7)).toEqual({ value: 7 });
    expect(ask).not.toHaveBeenCalled();
  });

  it('asks when the server wants an approval, and reports that nothing was changed', async () => {
    const send = vi.fn().mockRejectedValue(refusal);
    expect(await withApproval('delete', change, send)).toBeUndefined();
    expect(ask).toHaveBeenCalledWith(expect.objectContaining(change), send, expect.anything());
  });

  it('asks at once for somebody who may not make the change', async () => {
    const send = vi.fn();
    expect(await withApproval('manageSchema', change, send)).toBeUndefined();
    expect(send).not.toHaveBeenCalled();
    expect(ask).toHaveBeenCalledOnce();
  });

  it('passes other failures on', async () => {
    const conflict = new RequestError('Reload.', 409, 'conflict');
    await expect(withApproval('delete', change, () => Promise.reject(conflict))).rejects.toBe(conflict);
    expect(ask).not.toHaveBeenCalled();
  });
});

it('tells a needed approval from any other refusal', () => {
  expect(needsApproval(refusal)).toBe(true);
  expect(needsApproval({ status: 409, message: 'x', code: 'approval_required' })).toBe(true);
  expect(needsApproval(new Error('x'))).toBe(false);
  expect(needsApproval(null)).toBe(false);
});

it('sends the reason in a form that fits a header', () => {
  expect(bypassHeader(' Störung – jetzt ')).toEqual({ 'x-gesso-approval-bypass': 'St%C3%B6rung%20%E2%80%93%20jetzt' });
});

it('treats a page without a review as ready only when the site does not ask for one', () => {
  expect(isReady({ status: 'unenrolled', required: false })).toBe(true);
  expect(isReady({ status: 'unenrolled', required: true })).toBe(false);
  expect(isReady({ status: 'draft', required: false })).toBe(false);
  expect(isReady({ status: 'approved', required: true })).toBe(true);
});

it('explains who has to approve', () => {
  expect(approvalHint({ status: 'in_review', conflict: 'submitted', can_approve: false })).toContain('You sent');
  expect(approvalHint({ status: 'in_review', conflict: 'edited', can_approve: false })).toContain('You changed');
  expect(approvalHint({ status: 'in_review', conflict: null, can_approve: true })).toBe('');
  expect(approvalHint({ status: 'approved', conflict: 'edited', can_approve: false })).toBe('');
});

describe('review requests', () => {
  const view = { status: 'pending', outdated: false, conflict: null, canApprove: true } as RequestView;

  it('say what happens next', () => {
    expect(requestHint(view)).toContain('Approving makes this change');
    expect(requestHint({ ...view, canApprove: false })).toContain('waits for somebody');
    expect(requestHint({ ...view, canApprove: false, conflict: 'submitted' })).toContain('You sent this request');
    expect(requestHint({ ...view, canApprove: false, conflict: 'design' })).toContain('may change the design');
    expect(requestHint({ ...view, outdated: true })).toContain('cannot be approved');
    expect(requestHint({ ...view, status: 'declined' })).toBe('');
  });

  it('show values as text', () => {
    const values = [null, undefined, '', 'a', 0, false, true, [], ['a', 'b'], { a: 1 }];
    expect(values.map((value) => shown(value))).toEqual([
      'nothing', 'nothing', '(empty)', 'a', '0', 'no', 'yes', 'nothing', 'a, b', '{"a":1}',
    ]);
  });

  it('name what a new form asks', () => {
    const fields = [
      { kind: 'text', label: 'Date', required: true },
      { kind: 'select', label: 'Room', required: false, options: ['Blue', 'Red'] },
      { kind: 'email', label: 'Email', required: false },
    ];
    expect(shown(fields, 'fields')).toBe('Date (Short answer; required)\nRoom (Dropdown; Blue, Red)\nEmail (Email)');
    expect(shown(Date.UTC(2020, 5, 15), 'publishedAt')).toContain('2020');
    expect(['', 'open', 'data.summary', 'theme.paper'].map(rowName)).toEqual([
      'Everything', 'Takes messages', 'summary', 'theme.paper',
    ]);
    expect(['botCheck', 'botCheckKey', 'responseLimit', 'allowedOrigins'].map(rowName)).toEqual([
      'Bot check', 'Turnstile site key', 'Most messages', 'Allowed origins',
    ]);
  });
});

it('the review section starts open for those who cannot publish without it', () => {
  const page = { status: 'unenrolled', required: false, can_submit: true } as const;
  expect(reviewFirst(page, true)).toBe(false);
  expect(reviewFirst(page, false)).toBe(true);
  expect(reviewFirst({ ...page, can_submit: false }, false)).toBe(false);
  expect(reviewFirst({ ...page, required: true }, true)).toBe(true);
  expect(reviewFirst({ ...page, status: 'in_review' }, true)).toBe(true);
});

it('names what a change without a draft puts in place of what, also when a name has dots', () => {
  expect(rowName('offers.Dr. Cut · Berlin.price')).toBe('Dr. Cut · Berlin: Price');
  expect(rowName('order.St. Patrick’s Day')).toBe('St. Patrick’s Day');
  expect(rowName('imported.item')).toBe('Items');
  expect([rowName('links.1'), rowName('links.3')]).toEqual(['Menu', 'Menu (3)']);
  expect(rowName('plans.News')).toBe('News: goes online on');
  expect([shown(null, 'offers.Haircut · Berlin.offered'), shown(null, 'offers.Haircut · Berlin.price')]).toEqual(['as for all locations', 'nothing']);
  expect(shown('draft', 'pages.Home')).toBe('Not online');
  expect(shown('except', 'where.how')).toBe('All locations except');
  // Only another year than this one is named.
  const next = String(new Date().getFullYear() + 1);
  expect(shown(`${next}-02-01T09:00`, 'starts')).toContain(next);
  expect(shown(`${next}-02-01T09:00:00Z`, 'goesOffline')).toContain(next);
});

it('says in one line at which locations something was and will be offered', () => {
  const note = { path: 'offers.Haircut', before: 'a', after: 'b' };
  expect(linesOf([
    { path: 'where.how', before: 'only', after: 'all' }, { path: 'where.names.1', before: 'Coast', after: null }, { path: 'where.names.2', before: 'Hills', after: null }, note,
  ])).toEqual([{ path: 'where', before: 'Only Coast, Hills', after: 'All locations' }, note]);
  expect(linesOf([note])).toEqual([note]);
});
