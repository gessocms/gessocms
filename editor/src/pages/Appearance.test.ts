import { describe, expect, it } from 'vitest';
import { appearanceProblem, fontStatus, headHtmlFromInput, withLook } from './Appearance';
import { contrastNote, names } from './ThemeLook';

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

it('gives only a site that shows nothing yet the current look', () => {
  const doc = { revision: 0, components: [], links: [], theme: null };
  expect(withLook(doc).look).toBe(1);
  const old = { ...doc, links: [{ label: 'Work', href: '/work', depth: 0 }] };
  expect(withLook(old).look).toBeUndefined();
});

it('names the pages that do not follow the theme', () => {
  const pages = (n: number) => Array.from({ length: n }, (_, i) => ({ title: `P${i + 1}` }));
  expect(names(pages(1))).toBe('P1');
  expect(names(pages(3))).toBe('P1, P2 and P3');
  expect(names(pages(8))).toBe('P1, P2, P3, P4, P5 and 3 more');
});

it('warns about text that is hard to read on the paper color', () => {
  const theme = { font: 'system', ink: '#999999', paper: '#ffffff', spacing: 0 };
  expect(contrastNote(theme)).toContain('contrast 2.8:1');
  expect(contrastNote({ ...theme, ink: '#18181b' })).toBe('');
  expect(contrastNote({ ...theme, ink: '#18' })).toBe('');
});

it('names the field that the server would refuse', () => {
  const theme = { ink: '#18181b', paper: '#ffffff', font: 'system', spacing: 0 };
  const draft = { revision: 0, components: [], links: [{ label: 'Work', href: '/work', depth: 0 }], theme };
  expect(appearanceProblem(draft)).toBeNull();
  const link = (label: string, href: string) => appearanceProblem({ ...draft, links: [...draft.links, { label, href, depth: 0 }] });
  expect(link(' ', '/work')?.field).toBe('links.1.label');
  for (const href of ['work', '//evil.example', 'http://a.example', 'javascript:alert(1)', '/a b', 'https://', 'mailto:a@b.example']) {
    expect(link('Work', href)?.field, href).toBe('links.1.href');
  }
  expect(link('Work', 'https://a.example/x')).toBeNull();
  expect(appearanceProblem({ ...draft, theme: { ...theme, ink: 'red' } })?.field).toBe('theme.ink');
  expect(appearanceProblem({ ...draft, theme: { ...theme, accent: '#12' } })?.field).toBe('theme.accent');
  const button = (label: string, href: string) =>
    appearanceProblem({ ...draft, header: { show: true, center: false, line: false, button: { label, href } } });
  expect(button('Write to us', 'mailto:hello@example.com')).toBeNull();
  expect(button('', '/contact')?.field).toBe('header.label');
  expect(button('Contact', 'contact')?.field).toBe('header.href');
});
