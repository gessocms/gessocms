import { describe, expect, it } from 'vitest';
import { activityLine } from './activity';
import { auditQuery, detailText, eventName, NO_FILTER, subjectName } from './auditLogic';
import { tabOf, tabUrl } from './settingsTabs';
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
    expect(eventName('version_restore')).toBe('Version put back');
    expect(eventName('setup')).toBe('First owner created');
    expect(eventName('page.create')).toBe('Page created');
    expect(eventName('site.facts.undo')).toBe('Own details taken out again');
    expect(eventName('item.update')).toBe('Item changed');
    expect(eventName('item.unpublish')).toBe('Item unpublished');
    expect(eventName('collection.order')).toBe('Order of content types changed');
    expect(eventName('ai_key_save')).toBe('AI key saved');
    expect(eventName('extension.uninstall')).toBe('Extension removed');
    expect(eventName('connection.replace')).toBe('AI app replaced');
    expect(eventName('logout')).toBe('Signed out');
    expect(eventName('appearance.follow_theme')).toBe('Pages set to follow the colors and fonts');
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
    expect(text('change.keep', 'by Menu helper')).toBe('By Menu helper');
    expect(text('change.suggest', '01JH8Z0000000000000000000A: /menu, posts/rye')).toBe('/menu, posts/rye');
    expect(text('change.suggest', '01JH8Z0000000000000000000A: /menu, whole site')).toBe('/menu, the whole site');
    expect(text('change.suggest', '01JH8Z0000000000000000000A: /menu, /b, whole site and 3 more')).toBe('/menu, /b, the whole site, 3 more');
    expect(text('connection.create', 'Menu helper (chat.example), suggest')).toBe('Menu helper (chat.example), Suggest changes');
    expect(text('connection.create', 'Script (key), look')).toBe('Script (key), Look');
    expect(text('change_keep', '01HSTVD10ANNAAAAAAAAAAAAAA')).toBe('');
    expect(text('site.settings', 'en https://a.example')).toBe('Before: en https://a.example');
    expect(text('site.rename', 'From here to there')).toBe('Before: From here to there');
    expect(text('site.settings', 'language from "en" to "pt-BR"; public address from none to "https://a.example"'))
      .toBe('Language from "en" to "pt-BR"; public address from none to "https://a.example"');
    expect(text('page.update', 'title, slug')).toBe('Changed: title, address');
    expect(text('page.update', 'address from "/a" to "/b"')).toBe('Address from "/a" to "/b"');
    expect(text('approval.bypass', 'page.publish: typo')).toBe('Page published: typo');
    expect(text('page.schedule', '2020-03-01T09:30:00Z')).toContain('2020');
    expect(text('page.schedule', '2026-03-01T09:30:00Z')).not.toContain('T09');
    expect(text('media.upload', 'image/png 1067B 0 variants')).toBe('PNG, 1 KB');
    // The key is somebody's own word, and only the number is said another way.
    expect(text('field.deleting', 'image, 1 items')).toBe('image, 1 item');
    expect(text('invite_created', 'editor')).toBe('Editor');
    expect(text('ai_key_save', 'openai')).toBe('OpenAI');
    expect(text('version_restore', '1 block')).toBe('1 block');
    expect(text('version_save', 'settings')).toBe('settings');
    expect(text('role_changed', 'role from "viewer" to "editor"; may change the design from "no" to "yes"')).toBe('Role from "Viewer" to "Editor"; may change the design from "no" to "yes"');
    expect(text('site.rename', 'name from "role" to "yes"')).toBe('Name from "role" to "yes"');
    expect(text('form.submissions.delete', 'all 12 responses')).toBe('All: 12 messages');
    expect(text('appearance.update', 'around, theme')).toBe('Shared parts on every page, colors and fonts');
    expect(text('login', null)).toBe('');
    expect(detailText({ event: 'support.look', detail: 'media', edits: 3, since: 1 })).toMatch(/^Media, 3 times since /);
    expect(detailText({ event: 'support.look', detail: 'metrics' })).toBe('Statistics');
    expect(detailText({ event: 'support.look', detail: 'collections' })).toBe('Content types');
    expect(detailText({ event: 'support.look', detail: null, edits: 3, since: 1 })).toMatch(/^3 times since /);
  });

  it('says how many saves one row stands for', () => {
    const since = new Date(2020, 2, 1, 9, 30).getTime();
    expect(detailText({ event: 'change_keep', detail: null, edits: 12, since })).toMatch(/^12 saves since .*2020/);
    expect(detailText({ event: 'change_keep', detail: null, edits: 1, since: null })).toBe('');
  });
});

describe('mail settings', () => {
  const saved: MailView = {
    enabled: true, from: 'cms@example.com', resendConfigured: false, smtpHost: 'mail.example.com', smtpPort: null,
    smtpUsername: 'cms', smtpConfigured: true, waiting: 0, failures: [], fromServer: false, server: null,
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

  it('offers the mail of the server first where nothing was entered', () => {
    const none = { ...saved, enabled: false, from: '', smtpHost: '', smtpUsername: '', smtpConfigured: false };
    expect(mailDraft(none)).toMatchObject({ method: 'smtp', enabled: false });
    expect(mailDraft({ ...none, server: { from: 'host@example.com' } })).toMatchObject({ method: 'server', enabled: false });
    expect(mailDraft({ ...none, server: { from: 'host@example.com' }, fromServer: true })).toMatchObject({ method: 'server', enabled: true });
  });

  it('sends a secret only when it was typed, and clears the method not used', () => {
    expect(mailPayload(draft)).toEqual({
      enabled: true, fromServer: false, from: 'cms@example.com', smtpHost: 'mail.example.com', smtpUsername: 'cms', clearResendApiKey: true,
    });
    expect(mailPayload({ ...draft, method: 'server' })).toEqual({ enabled: false, fromServer: true });
    expect(mailPayload({ ...draft, method: 'server', enabled: false })).toEqual({ enabled: false, fromServer: false });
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

it('tells a decision about a suggestion from an edit', () => {
  expect(activityLine('suggestion.discard', 'Rita', 'page', 'Menu helper').what).toBe('discarded a suggestion by Menu helper for');
  expect(activityLine('suggestion.keep', 'Rita', 'part', 'Menu helper').what).toBe('kept a suggestion by Menu helper on');
  expect(activityLine('suggestion.undo', 'Rita').what).toBe('took back a suggestion of the AI on');
  expect(detailText({ event: 'change_undo', detail: 'suggestion by Menu helper (v2) (ch_hp0pjves), discarded' })).toBe('Suggestion by Menu helper (v2), discarded');
  expect(detailText({ event: 'change_undo', detail: 'AI suggestion, taken back' })).toBe('AI suggestion, taken back');
});

it('opens the screen that an address names', () => {
  for (const tab of ['Themes', 'Audit log', 'Preview links', 'AI settings', 'Overview']) expect(tabOf(tabUrl(tab))).toBe(tab);
  expect(tabOf('')).toBe('Overview');
  expect(tabOf('?tab=nowhere')).toBe('Overview');
  expect(tabOf('?request=r1')).toBe('Overview');
  // Screens that are gone lead to the one that has their work now.
  expect(tabOf('?tab=Inbox')).toBe('Overview');
  expect(tabOf('?tab=Plugins')).toBe('Marketplace');
  expect(tabOf('?item=i1')).toBe('Collections');
  expect(tabOf('?panel=forms&form=f')).toBe('Forms');
});
