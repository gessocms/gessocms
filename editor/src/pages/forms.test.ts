import type { Field } from './formFields';
import { expect, it } from 'vitest';
import shop from '../../../templates/local-business.json';
import {
  csvUrl, deletionBatches, fieldPayload, MAX_FIELDS, parseOptions, settingsDraft, settingsPayload, type FormSettings, summaryOf } from './formsLogic';
import { callUrl, mailUrl } from '../layers/dial';

it('caps forms at 30 fields and builds a CSV export path', () => {
  expect(MAX_FIELDS).toBe(30);
  expect(csvUrl('abc')).toBe('/api/editor/forms/abc/submissions.csv');
});

it('keeps select options and drops them for other kinds', () => {
  expect(parseOptions(' Red \n\nBlue\n')).toEqual(['Red', 'Blue']);
  expect(fieldPayload({ label: 'Color', kind: 'select', required: true, options: ['Red'] })).toEqual({
    label: 'Color', kind: 'select', required: true, options: ['Red'],
  });
  expect(fieldPayload({ label: 'Name', kind: 'text', required: true, options: ['x'] })).toEqual({
    label: 'Name', kind: 'text', required: true,
  });
});

const saved: FormSettings = {
  allowedOrigins: ['https://a.example'], maxSubmissions: 50, retentionDays: null, turnstileSiteKey: '', turnstileConfigured: false,
  notifyEmail: '', notifyFrom: '', resendConfigured: true, smtpHost: 'mail.example.com', smtpPort: 465, smtpUsername: 'cms', smtpConfigured: true,
};

it('sends secrets only when they were typed or are to be removed', () => {
  const draft = settingsDraft(saved);
  const body = settingsPayload(draft);
  for (const secret of ['smtpPassword', 'resendApiKey', 'turnstileSecret', 'clearResendApiKey']) expect(body).not.toHaveProperty(secret);
  expect(body).toMatchObject({ allowedOrigins: ['https://a.example'], maxSubmissions: 50, retentionDays: 0, smtpPort: 465 });
  expect(settingsPayload({ ...draft, clearResendApiKey: true })).toMatchObject({ clearResendApiKey: true });
  expect(settingsPayload({ ...draft, smtpPassword: 'new', retentionDays: '30' })).toMatchObject({ smtpPassword: 'new', retentionDays: 30 });
});

it('deletes any number of responses in requests the server accepts', () => {
  const ids = Array.from({ length: 1001 }, (_, id) => id);
  const batches = deletionBatches({ ids });
  expect(batches.map(batch => 'ids' in batch && batch.ids.length)).toEqual([500, 500, 1]);
  expect(batches.flatMap(batch => 'ids' in batch ? batch.ids : [])).toEqual(ids);
  expect(deletionBatches({ all: true })).toEqual([{ all: true }]);
});

it('says who wrote and what, in one line', () => {
  const field = (label: string, kind: Field['kind']) => ({ label, kind, required: false });
  const fields = [field('Your name', 'text'), field('Email', 'email'), field('What is it about?', 'textarea')];
  expect(summaryOf(fields, ['Ida Holm', 'ida@example.com', 'Ten roses\non Friday'])).toEqual({ who: 'Ida Holm', text: 'Ten roses on Friday', mail: 'ida@example.com', phone: '' });
  expect(summaryOf(fields, ['', 'ida@example.com', '']).who).toBe('ida@example.com');
  expect(summaryOf([field('Day', 'text'), field('Guests', 'text')], ['Friday', '12'])).toEqual({ who: 'Friday', text: '12', mail: '', phone: '' });
  expect(summaryOf(fields, [])).toEqual({ who: '–', text: '', mail: '', phone: '' });
});

/** The form of the starter has one field for either of them. */
it('finds where an answer goes in any field', () => {
  const fields = shop.forms[0].fields as Field[];
  expect(fields.map(({ kind }) => kind)).not.toContain('email');
  const of = (contact: string, text = 'Ten roses') => {
    const { mail, phone } = summaryOf(fields, ['Tom', contact, text]);
    return { mail, phone };
  };
  expect(of('tom@example.test')).toEqual({ mail: 'tom@example.test', phone: '' });
  expect(of('0221 555 014')).toEqual({ mail: '', phone: '0221 555 014' });
  expect(of('Tom <tom@example.test>, or 555-0142.')).toEqual({ mail: 'tom@example.test', phone: '555-0142' });
  expect(of('Knock twice', 'On 05.06.2027 14 people, for 1200. Call +49 (0)221 555 014 or write to a.b+c@mail.example.')).toEqual({ mail: 'a.b+c@mail.example', phone: '+49 (0)221 555 014' });
  expect(of('Knock twice', 'Ten roses on 05.06.2027 for order 20270605')).toEqual({ mail: '', phone: '' });
  // What the field asked for comes first.
  expect(of('tom@example.test', 'My sister is ann@example.test').mail).toBe('tom@example.test');
});

it('never puts more into a link than one address or one number', () => {
  const field = [{ label: 'Email or telephone', kind: 'text' as const, required: true }];
  const bad = [
    'tom@example.test?bcc=all@example.test', 'tom@example.test?subject=Hello&body=World', 'tom@example.test,ann@example.test', 'tom%0d%0aBcc:x@example.test',
    'a&b@example.test', 'tom@example.test%3Fcc=x@y.test', '"tom?cc"@example.test', 'javascript:alert(1)@x', 'tom@localhost',
  ];
  for (const answer of bad) expect(summaryOf(field, [answer]).mail, answer).toBe('');
  expect(mailUrl("o'neil+shop@example.test")).toBe('mailto:o%27neil%2Bshop@example.test');
  expect(callUrl('+49 (0)221 555-014')).toBe('tel:+49221555014');
  expect(callUrl('0221/555 014;ext=9,*21#')).toBe('tel:0221555014921');
  for (const answer of ['0221 555 014;phone-context=evil', '0221 555 014,,99#']) expect(callUrl(summaryOf(field, [answer]).phone), answer).toMatch(/^tel:\+?\d*$/);
});
