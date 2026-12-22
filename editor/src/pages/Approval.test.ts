import { expect, it } from 'vitest';
import { decided } from './Approval';

it('says what a decision did and who acts next', () => {
  const state = { required: true, submitted_by: 'Cora' };
  expect(decided('approve', state, false)).toBe('You approved this draft. An editor or owner can publish it now.');
  expect(decided('approve', state, true)).toContain('You can publish it now.');
  expect(decided('request_changes', state, false)).toContain('Cora finds your note');
  expect(decided('request_changes', { required: true, submitted_by: null }, false)).toContain('The author finds');
  expect(decided('submit', state, false)).toContain('Somebody else can approve it now.');
  // On a site that asks for approval the page still needs one.
  expect(decided('withdraw', state, true)).toBe('You withdrew this draft from review.');
  expect(decided('withdraw', { required: false, submitted_by: null }, true)).toContain('without a review');
});
