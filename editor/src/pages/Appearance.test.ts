import { describe, expect, it } from 'vitest';
import { appearanceProblem, fontStatus, headHtmlFromInput } from './Appearance';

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

it('names the field that the server would refuse', () => {
  const theme = { ink: '#18181b', paper: '#ffffff', font: 'system' } as never;
  const draft = { revision: 0, components: [], links: [{ label: 'Work', href: '/work', depth: 0 }], theme };
  expect(appearanceProblem(draft)).toBeNull();
  const link = (label: string, href: string) => appearanceProblem({ ...draft, links: [...draft.links, { label, href, depth: 0 }] });
  expect(link(' ', '/work')?.field).toBe('links.1.label');
  for (const href of ['work', '//evil.example', 'http://a.example', 'javascript:alert(1)', '/a b', 'https://']) {
    expect(link('Work', href)?.field, href).toBe('links.1.href');
  }
  expect(link('Work', 'https://a.example/x')).toBeNull();
  expect(appearanceProblem({ ...draft, theme: { ink: 'red', paper: '#ffffff' } as never })?.field).toBe('theme.ink');
});
