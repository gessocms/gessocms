import { expect, it } from 'vitest';
import { isTask, isTold, nextStep, placeOf, whatHappened } from './desk';

const about = { pageId: 'p 1', itemId: null, threadId: null, reviewId: null };
const says = (event: Parameters<typeof whatHappened>[0]) => whatHappened(event).join('');

it('says what somebody did, and what nobody did', () => {
  expect(says({ kind: 'mention', by: 'Ann' })).toBe('Ann mentioned you');
  expect(says({ kind: 'mention', by: null })).toBe('Somebody mentioned you');
  expect(says({ kind: 'review', by: 'Will' })).toBe('Will sent this for review');
  expect(says({ kind: 'schedule_failed', by: null })).toBe('Could not go online as planned');
  expect(says({ kind: 'something_new', by: 'Ann' })).toBe('Ann changed this');
});

it('names guests as guests, apart from the words around the name', () => {
  expect(whatHappened({ kind: 'reply', by: 'Cleo', guest: true, count: 1 })).toEqual(['', 'Cleo', ' (guest) answered a comment']);
  expect(whatHappened({ kind: 'reply', by: 'Cleo', guest: true, count: 5 })).toEqual(['5 new comments by guests, the last by ', 'Cleo', '']);
});

it('tells about apps and keys, and leads to them', () => {
  expect(says({ kind: 'app_connected', by: null })).toBe('New app connected to your account');
  expect(says({ kind: 'key_made', by: null })).toBe('New key for an AI app or script on your account');
  expect(says({ kind: 'api_key_made', by: null })).toBe('New API key on your account');
  expect(placeOf({ ...about, pageId: null, kind: 'api_key_made' })).toBe('?tab=API%20keys');
  for (const kind of ['app_connected', 'key_made']) expect(placeOf({ ...about, pageId: null, kind })).toBe('?tab=AI%20apps');
});

it('leads to where it is settled', () => {
  expect(placeOf({ ...about, kind: 'review' })).toBe('?page=p%201&review=1');
  expect(placeOf({ ...about, kind: 'changes' })).toBe('?page=p%201&review=1');
  expect(placeOf({ ...about, pageId: null, itemId: 'i', kind: 'review' })).toBe('?item=i&review=1');
  // The note is above the fields that have to change.
  expect(placeOf({ ...about, pageId: null, itemId: 'i', kind: 'changes' })).toBe('?item=i');
  expect(placeOf({ ...about, pageId: null, itemId: 'i', kind: 'changes_requested' })).toBe('?item=i');
  expect(placeOf({ ...about, kind: 'unread' })).toBe('?page=p%201');
  expect(placeOf({ ...about, pageId: null, itemId: 'i 1', kind: 'mention', threadId: 't' })).toBe('?item=i%201&comment=t');
  expect(placeOf({ ...about, pageId: null, kind: 'request', reviewId: 'r/1' })).toBe('?request=r%2F1');
  expect(placeOf({ ...about, pageId: null, kind: 'request_approved' })).toBe('?tab=Overview');
  expect(placeOf({ ...about, pageId: null, kind: 'location_request' })).toBe('?tab=Locations&view=services');
  expect(says({ kind: 'location_request', by: 'Ann' })).toBe('Ann asks if this may be done');
  expect(isTask('location_request')).toBe(true);
});

it('leads from what an app suggests to its review', () => {
  expect(says({ kind: 'suggestion', by: 'Claude', count: 2 })).toBe('Claude suggests 2 changes');
  expect(says({ kind: 'suggestion', by: 'Claude', count: 1 })).toBe('Claude suggests 1 change');
  expect(placeOf({ ...about, pageId: null, id: 'ch_4k2p', kind: 'suggestion' })).toBe('?change=ch_4k2p');
  expect(nextStep('suggestion')).toBe('Review');
});

it('tells about releases, days that end and people who suggest a text, and leads to them', () => {
  const release = { ...about, pageId: null, id: 'r1', releaseId: 'r1' };
  expect(says({ kind: 'release_review', by: 'Cora' })).toBe('Cora sent this for review');
  expect(placeOf({ ...release, kind: 'release_review' })).toBe('?release=r1');
  expect(placeOf({ ...release, id: 'n', kind: 'release_approved' })).toBe('?release=r1');
  expect(says({ kind: 'end_done', by: null })).toBe('Went offline as planned');
  expect(says({ kind: 'end_failed', by: null })).toBe('Could not go offline as planned');
  expect(says({ kind: 'suggested', by: 'Rea', count: 1 })).toBe('Rea suggests 1 change');
  expect(placeOf({ ...about, id: 'ch_1', kind: 'suggested' })).toBe('?change=ch_1');
  expect(['release_review', 'release_changes', 'suggested'].every(isTask)).toBe(true);
  expect(['release_approved', 'end_done'].some(isTask)).toBe(false);
});

it('offers what is approved to whoever may publish, until it is online', () => {
  const ready = { kind: 'ready', id: 'p1', by: 'Rea', pageId: 'p1', itemId: null, threadId: null, reviewId: null };
  expect(whatHappened(ready).join('')).toBe('Rea approved this');
  expect(nextStep('ready')).toBe('Publish');
  expect(placeOf(ready)).toBe('?page=p1&review=1');
  expect(placeOf({ ...ready, kind: 'release_ready', pageId: null, releaseId: 'r1' })).toBe('?release=r1');
  expect(['ready', 'release_ready'].every((kind) => isTask(kind) && !isTold({ kind }))).toBe(true);
});

it('keeps a task until it is done, and news until it is read', () => {
  expect(['review', 'changes', 'request', 'suggestion', 'unread'].every(isTask)).toBe(true);
  expect(['review_approved', 'mention', 'schedule_published', 'comment', 'key_made'].some(isTask)).toBe(false);
});
