import { describe, expect, it } from 'vitest';
import { activityLine } from './activity';
import { auditQuery, eventName, NO_FILTER } from './auditLogic';
import { noticeLabel, noticeLink } from './Inbox';
import { keepsPassword, mailDraft, mailPayload, type MailView } from './mailLogic';

describe('audit log', () => {
  it('sends only the filters that are set', () => {
    expect(auditQuery(NO_FILTER)).toBe('');
    expect(auditQuery({ ...NO_FILTER, category: 'forms', text: ' a&b ' }, 9)).toBe('?category=forms&text=a%26b&before=9');
  });

  it('includes the whole last day', () => {
    const query = new URLSearchParams(auditQuery({ ...NO_FILTER, from: '2026-03-01', until: '2026-03-01' }));
    expect(Number(query.get('from'))).toBe(new Date(2026, 2, 1).getTime());
    expect(Number(query.get('until'))).toBe(new Date(2026, 2, 2).getTime());
  });

  it('names events', () => {
    expect(eventName('login_failed')).toBe('Sign-in failed');
    expect(eventName('page.schedule.cancel')).toBe('Page schedule cancel');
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
  expect(noticeLabel({ kind: 'schedule_failed', actorName: null })).toBe('Scheduled publishing failed');
  expect(noticeLabel({ kind: 'mention', actorName: 'Ann' })).toBe('Ann mentioned you');
  expect(noticeLabel({ kind: 'mention', actorName: null })).toBe('A team member mentioned you');
  expect(noticeLink({ ...notice, kind: 'comment' })).toContain('page=p%201');
  expect(noticeLink({ ...notice, pageId: null, itemId: 'i 1', kind: 'mention', threadId: 't' })).toBe('?item=i%201&comment=t');
  expect(noticeLink({ ...notice, kind: 'request_approved', reviewId: 'r/1' })).toBe('?request=r%2F1');
});
