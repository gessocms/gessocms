import { describe, expect, it } from 'vitest';
import { fontStatus, headHtmlFromInput } from './Appearance';

describe('custom head HTML', () => {
  it('sends an empty string when the field is cleared so the server can remove it', () => {
    expect(headHtmlFromInput('')).toBe('');
    expect(JSON.stringify({ head_html: headHtmlFromInput('') })).toBe('{"head_html":""}');
    expect(headHtmlFromInput('<meta name="x" content="y">')).toBe('<meta name="x" content="y">');
  });
});

it('says where visitors load the web font from', () => {
  expect(fontStatus(null)).toBe('');
  expect(fontStatus({ css: 'ab', files: 1, bytes: 20480 })).toContain('your own site: 1 file, 20 KB');
  const linked = fontStatus({ files: 0, bytes: 0, reason: 'The font service could not be reached.' });
  expect(linked).toBe('Loaded from the font service. The font service could not be reached.');
});
