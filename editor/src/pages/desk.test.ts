import { expect, it } from 'vitest';
import { isTask, placeOf, whatHappened } from './desk';

const about = { pageId: 'p 1', itemId: null, threadId: null, reviewId: null };

it('says what somebody did, and what nobody did', () => {
  expect(whatHappened({ kind: 'mention', by: 'Ann' })).toBe('Ann mentioned you');
  expect(whatHappened({ kind: 'mention', by: null })).toBe('Somebody mentioned you');
  expect(whatHappened({ kind: 'review', by: 'Will' })).toBe('Will sent this for review');
  expect(whatHappened({ kind: 'schedule_failed', by: null })).toBe('Could not go online as planned');
  expect(whatHappened({ kind: 'something_new', by: 'Ann' })).toBe('Ann changed this');
});

it('leads to where it is settled', () => {
  expect(placeOf({ ...about, kind: 'review' })).toBe('?page=p%201&review=1');
  expect(placeOf({ ...about, kind: 'unread' })).toBe('?page=p%201');
  expect(placeOf({ ...about, pageId: null, itemId: 'i 1', kind: 'mention', threadId: 't' })).toBe('?item=i%201&comment=t');
  expect(placeOf({ ...about, pageId: null, kind: 'request', reviewId: 'r/1' })).toBe('?request=r%2F1');
  expect(placeOf({ ...about, pageId: null, kind: 'request_approved' })).toBe('?tab=Overview');
});

it('keeps a task until it is done, and news until it is read', () => {
  expect(['review', 'changes', 'request', 'unread'].every(isTask)).toBe(true);
  expect(['review_approved', 'mention', 'schedule_published'].some(isTask)).toBe(false);
});
