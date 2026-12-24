import { describe, expect, it } from 'vitest';
import { activityLine } from './activity';
import { auditQuery, detailText, eventName, NO_FILTER, subjectName } from './auditLogic';
import { tabOf, tabUrl } from './settingsTabs';
import { noticeLabel, noticeLink } from './Inbox';
import { keepsPassword, mailDraft, mailPayload, type MailView } from './mailLogic';

describe('audit log', () => {
  it('sends only the filters that are set', () => {
    expect(auditQuery(NO_FILTER)).toBe('?steps=false');
    const every = { ...NO_FILTER, steps: true };
    expect(auditQuery(every)).toBe('');
    expect(auditQuery({ ...every, category: 'forms', text: ' a&b ' }, 9)).toBe('?category=forms&text=a%26b&before=9');
  });

  it('includes the whole last day', () => {
    const query = new URLSearchParams(auditQuery({ ...NO_FILTER, from: '2026-03-01', until: '2026-03-01' }));
    expect(Number(query.get('from'))).toBe(new Date(2026, 2, 1).getTime());
    expect(Number(query.get('until'))).toBe(new Date(2026, 2, 2).getTime());
  });

  it('names events', () => {
    expect(eventName('login_failed')).toBe('Sign-in failed');
    expect(eventName('page.schedule.cancel')).toBe('Page schedule cancelled');
    expect(eventName('page.create')).toBe('Page created');
    expect(eventName('item.update')).toBe('Item changed');
    expect(eventName('item.unpublish')).toBe('Item taken offline');
    expect(eventName('collection.order')).toBe('Collection order changed');
    expect(eventName('ai_key_save')).toBe('AI key saved');
    expect(eventName('extension.uninstall')).toBe('Extension removed');
    expect(eventName('connection.replace')).toBe('AI app replaced');
    expect(eventName('logout')).toBe('Signed out');
    expect(eventName('appearance.follow_theme')).toBe('Pages set to follow the theme');
    expect(eventName('backup.download')).toBe('Backup downloaded');
    expect(eventName('something')).toBe('Something');
  });

  it('shows names instead of the ids of records', () => {
    const id = '01HSTVD10ANNAAAAAAAAAAAAAA';
    expect(subjectName({ label: 'About', subject: id })).toBe('About');
    expect(subjectName({ label: null, subject: id })).toBe('');
    expect(subjectName({ label: null, subject: 'f'.repeat(64) })).toBe('');
    expect(subjectName({ label: null, subject: 'plausible' })).toBe('plausible');
  });

  it('labels details that were recorded without a label', () => {
    const text = (event: string, detail: string | null) => detailText({ event, detail });
    expect(text('change_keep', '01HSTVD10ANNAAAAAAAAAAAAAA')).toBe('');
    expect(text('site.settings', 'en https://a.example')).toBe('Before: en https://a.example');
    expect(text('site.rename', 'From here to there')).toBe('Before: From here to there');
    expect(text('site.settings', 'language from "en" to "pt-BR"; public address from none to "https://a.example"'))
      .toBe('Language from "en" to "pt-BR"; public address from none to "https://a.example"');
    expect(text('page.update', 'title, slug')).toBe('Changed: title, address');
    expect(text('page.update', 'address from "/a" to "/b"')).toBe('Address from "/a" to "/b"');
    expect(text('approval.bypass', 'page.publish: typo')).toBe('Page published: typo');
    expect(text('page.schedule', '2026-03-01T09:30:00Z')).toContain('2026');
    expect(text('page.schedule', '2026-03-01T09:30:00Z')).not.toContain('T09');
    expect(text('media.upload', 'image/png 1067B 0 variants')).toBe('PNG, 1 KB');
    expect(text('invite_created', 'editor')).toBe('Editor');
    expect(text('ai_key_save', 'openai')).toBe('OpenAI');
    expect(text('login', null)).toBe('');
  });

  it('says how many saves one row stands for', () => {
    const since = new Date(2026, 2, 1, 9, 30).getTime();
    expect(detailText({ event: 'change_keep', detail: null, edits: 12, since })).toMatch(/^12 saves since .*2026/);
    expect(detailText({ event: 'change_keep', detail: null, edits: 1, since: null })).toBe('');
  });
});

describe('mail settings', () => {
  const saved: MailView = {
    enabled: true, from: 'cms@example.com', resendConfigured: false, smtpHost: 'mail.example.com', smtpPort: null,
    smtpUsername: 'cms', smtpConfigured: true, waiting: 0, failures: [],
  };
  const draft = mailDraft(saved);

  it('keeps the password only for the same server and account', () => {
    expect(keepsPassword(saved, draft)).toBe(true);
    expect(keepsPassword(saved, { ...draft, smtpHost: ' Mail.Example.com ', smtpPort: '587' })).toBe(true);
    expect(keepsPassword(saved, { ...draft, smtpHost: 'evil.example' })).toBe(false);
    expect(keepsPassword(saved, { ...draft, smtpPort: '25' })).toBe(false);
    expect(keepsPassword(saved, { ...draft, smtpUsername: 'other' })).toBe(false);
    expect(keepsPassword({ ...saved, smtpConfigured: false }, draft)).toBe(false);
  });

  it('sends a secret only when it was typed, and clears the method not used', () => {
    expect(mailPayload(draft)).toEqual({
      enabled: true, from: 'cms@example.com', smtpHost: 'mail.example.com', smtpUsername: 'cms', clearResendApiKey: true,
    });
    expect(mailPayload({ ...draft, method: 'resend', resendApiKey: 'key' })).toMatchObject({
      resendApiKey: 'key', smtpHost: '', clearSmtpPassword: true,
    });
  });
});

it('says who did something, and what Gesso did by itself', () => {
  expect(activityLine('page.publish', 'Ann')).toEqual({ who: 'Ann', what: 'published' });
  expect(activityLine('page.publish', null).who).toBe('Former member');
  expect(activityLine('item.publish', 'Ann').what).toBe('published');
  expect(activityLine('item.update', 'Ann').what).toBe('edited');
  expect(activityLine('item.schedule.failed', null)).toEqual({ who: 'Gesso', what: 'could not publish on schedule' });
  expect(activityLine('page.schedule.failed', 'Ann')).toEqual({ who: 'Gesso', what: 'could not publish on schedule' });
});

it('labels and links notifications', () => {
  const notice = { pageId: 'p 1', threadId: null, reviewId: null };
  expect(noticeLabel({ kind: 'schedule_failed', actorName: null }).join('')).toBe('Scheduled publishing failed');
  expect(noticeLabel({ kind: 'mention', actorName: 'Ann' }).join('')).toBe('Ann mentioned you');
  expect(noticeLabel({ kind: 'reply', actorName: 'Cleo', guest: true }).join('')).toBe('Cleo (guest) replied to a comment');
  expect(noticeLabel({ kind: 'mention', actorName: null }).join('')).toBe('A team member mentioned you');
  expect(noticeLabel({ kind: 'reply', actorName: 'Cleo', guest: true, count: 5 }).join('')).toBe('5 new comments by guests, the last by Cleo');
  expect(noticeLink({ ...notice, kind: 'comment' })).toContain('page=p%201');
  expect(noticeLink({ ...notice, pageId: null, itemId: 'i 1', kind: 'mention', threadId: 't' })).toBe('?item=i%201&comment=t');
  expect(noticeLink({ ...notice, kind: 'app_connected' })).toBe('?tab=AI%20apps');
  expect(noticeLabel({ kind: 'app_connected', actorName: null }).join('')).toBe('New app connected to your account');
  expect(noticeLink({ ...notice, kind: 'key_made' })).toBe('?tab=AI%20apps');
  expect(noticeLabel({ kind: 'key_made', actorName: null }).join('')).toBe('New key for an AI app or script on your account');
  expect(noticeLink({ ...notice, kind: 'request_approved', reviewId: 'r/1' })).toBe('?request=r%2F1');
});

it('opens the screen that an address names', () => {
  for (const tab of ['Themes', 'Audit log', 'Preview links', 'AI settings', 'Overview']) expect(tabOf(tabUrl(tab))).toBe(tab);
  expect(tabOf('')).toBe('Overview');
  expect(tabOf('?tab=nowhere')).toBe('Overview');
  expect(tabOf('?request=r1')).toBe('Inbox');
  expect(tabOf('?item=i1')).toBe('Collections');
  expect(tabOf('?panel=forms&form=f')).toBe('Forms');
});
