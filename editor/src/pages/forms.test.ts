import type { Field } from './formFields';
import { expect, it } from 'vitest';
import {
  csvUrl, deletionBatches, fieldPayload, MAX_FIELDS, parseOptions, settingsDraft, settingsPayload, type FormSettings, summaryOf } from './formsLogic';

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
  expect(summaryOf(fields, ['Ida Holm', 'ida@example.com', 'Ten roses\non Friday'])).toEqual({ who: 'Ida Holm', text: 'Ten roses on Friday', mail: 'ida@example.com' });
  expect(summaryOf(fields, ['', 'ida@example.com', '']).who).toBe('ida@example.com');
  expect(summaryOf([field('Day', 'text'), field('Guests', 'text')], ['Friday', '12'])).toEqual({ who: 'Friday', text: '12', mail: '' });
  expect(summaryOf(fields, [])).toEqual({ who: '–', text: '', mail: '' });
});
