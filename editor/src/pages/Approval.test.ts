import { expect, it } from 'vitest';
import { decided, lookAgain, mayGoAnyway } from './Approval';

it('says what a decision did and who acts next', () => {
  const state = { required: true, submitted_by: 'Cora' };
  expect(decided('approve', state, false)).toBe('You approved it. Somebody who publishes can put it online now.');
  expect(decided('approve', state, true)).toContain('You can publish it now.');
  expect(decided('request_changes', state, false)).toContain('Cora finds your note');
  expect(decided('request_changes', { required: true, submitted_by: null }, false)).toContain('The author finds');
  expect(decided('submit', state, false)).toContain('Somebody else can approve it now.');
  // On a site that asks for approval the page still needs one.
  expect(decided('withdraw', state, true)).toBe('You took it back.');
  expect(decided('withdraw', { required: false, submitted_by: null }, true)).toContain('without a review');
});

it('says why a draft needs another look, and who can give it', () => {
  const step = (action: string) => [{ action, by: 'Cleo', note: '', at: 1, current: false }];
  const after = lookAgain({ status: 'draft', history: step('approved'), reviewers: ['Ana', 'Ben'] });
  expect(after).toContain('changed after it was approved, so somebody else has to look at it once more. Ana or Ben can approve it.');
  expect(lookAgain({ status: 'draft', history: step('submitted'), reviewers: [] })).toMatch(/has to be sent again\. Nobody else can approve it now\./);
  expect(lookAgain({ status: 'approved', history: step('approved'), reviewers: [] })).toBe('');
});

it('lets an owner publish a draft that changed after a review nobody demanded', () => {
  const step = [{ action: 'approved', by: 'Cleo', note: '', at: 1, current: false }];
  const owner = { status: 'draft', required: false, can_bypass: true, history: step, reviewers: ['Ana'] } as const;
  expect(mayGoAnyway(owner)).toBe(true);
  expect(lookAgain({ ...owner, reviewers: ['Ana'] })).toBe('This was changed after its review. Send it for review once more, or publish it as it is. Ana can approve it.');
  // Where the site asks for approval, for whoever is no owner, and while somebody is looking at it, the review decides.
  for (const other of [{ required: true }, { can_bypass: false }, { status: 'in_review' }, { status: 'changes_requested' }] as const) expect(mayGoAnyway({ ...owner, ...other })).toBe(false);
});
