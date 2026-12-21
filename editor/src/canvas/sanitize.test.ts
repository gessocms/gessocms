import { describe, expect, it } from 'vitest';
import { FRAME_SCRIPT, FRAME_SRCDOC, FRAME_STYLE } from './frame';
import { NODE_KINDS } from './kinds';
import { safeHref, safeUrl, sanitizeInline } from './sanitize';

describe('safeUrl', () => {
  it('allows http(s) and same-origin paths', () => {
    expect(safeUrl('https://example.com/a.png')).toBe('https://example.com/a.png');
    expect(safeUrl('http://localhost:4848/x')).toBe('http://localhost:4848/x');
    expect(safeUrl('/media/hero.png')).toBe('/media/hero.png');
  });

  it('rejects script, svg data, and protocol-relative URLs', () => {
    expect(safeUrl('javascript:alert(1)')).toBe('');
    expect(safeUrl('data:text/html,<h1>x</h1>')).toBe('');
    expect(safeUrl('//evil.example/x')).toBe('');
    expect(safeUrl('data:image/svg+xml;base64,PHN2Zz4=', true)).toBe('');
    expect(safeUrl('ftp://x')).toBe('');
    expect(safeUrl(1)).toBe('');
    expect(safeUrl('/\t/evil.example')).toBe('');
    expect(safeUrl('/\n/evil.example')).toBe('');
  });

  it('allows raster data images only', () => {
    expect(safeUrl('data:image/png;base64,QUJD', true)).toBe('data:image/png;base64,QUJD');
    expect(safeUrl('data:image/png;base64,QUJD', false)).toBe('');
  });
});

describe('safeHref', () => {
  it('allows https, http, same-origin paths, hash, and mailto only', () => {
    expect(safeHref('https://example.com/a')).toBe('https://example.com/a');
    expect(safeHref('http://localhost/x')).toBe('http://localhost/x');
    expect(safeHref('/about')).toBe('/about');
    expect(safeHref('#section')).toBe('#section');
    expect(safeHref('mailto:hi@example.com')).toBe('mailto:hi@example.com');
  });

  it('rejects javascript, data, protocol-relative, and other schemes', () => {
    expect(safeHref('javascript:alert(1)')).toBe('');
    expect(safeHref('JAVASCRIPT:alert(1)')).toBe('');
    expect(safeHref('data:text/html,x')).toBe('');
    expect(safeHref('vbscript:x')).toBe('');
    expect(safeHref('//evil.example/x')).toBe('');
    expect(safeHref('ftp://x')).toBe('');
    expect(safeHref('mailto:hi@example.com?to=javascript:alert(1)')).toBe('');
    expect(safeHref('/\\evil')).toBe('');
    expect(safeHref('  ')).toBe('');
  });
});

describe('sanitizeInline', () => {
  it('keeps bold, italic, and safe links', () => {
    expect(sanitizeInline('<b>Hi</b>')).toBe('<b>Hi</b>');
    expect(sanitizeInline('<strong>Hi</strong>')).toBe('<strong>Hi</strong>');
    expect(sanitizeInline('<i>Hi</i>')).toBe('<i>Hi</i>');
    expect(sanitizeInline('<em>Hi</em>')).toBe('<em>Hi</em>');
    expect(sanitizeInline('<a href="https://ex.com">ok</a>')).toBe('<a href="https://ex.com">ok</a>');
    expect(sanitizeInline('<a href="/p">ok</a>')).toBe('<a href="/p">ok</a>');
    expect(sanitizeInline('<a href="#x">ok</a>')).toBe('<a href="#x">ok</a>');
    expect(sanitizeInline('<a href="mailto:a@b.c">ok</a>')).toBe('<a href="mailto:a@b.c">ok</a>');
  });

  it('strips scripts, images, and event handlers with no raw HTML injection', () => {
    expect(sanitizeInline('<b onclick="alert(1)">x</b><script>alert(1)</script>')).toBe('<b>x</b>');
    expect(sanitizeInline('<img src=x onerror=alert(1)>')).toBe('');
    expect(sanitizeInline('<a href="javascript:alert(1)">x</a>')).toBe('<a>x</a>');
    expect(sanitizeInline('<p>para</p>')).toBe('para');
    expect(sanitizeInline('a < b & c')).toBe('a &lt; b &amp; c');
  });
});

describe('FRAME_SRCDOC', () => {
  it('injects the tested safeUrl and cssOk into the iframe boot script', () => {
    expect(FRAME_SRCDOC).toContain('function bootCanvas');
    expect(FRAME_SRCDOC).toContain('function safeUrl');
    expect(FRAME_SRCDOC).toContain('function cssOk');
    expect(FRAME_SRCDOC).toContain('mailto:');
    expect(FRAME_SRCDOC).toContain('execCommand');
    expect(FRAME_SRCDOC).toContain('gesso:link');
    expect(FRAME_SRCDOC).not.toContain('prompt(');
    expect(FRAME_SRCDOC).toContain('<style>' + FRAME_STYLE + '</style>');
    expect(FRAME_SRCDOC).toContain('<script>' + FRAME_SCRIPT + '</script>');
  });
});

describe('NODE_KINDS', () => {
  it('lists the alpha kinds', () => {
    expect([...NODE_KINDS]).toEqual([
      'section',
      'container',
      'heading',
      'text',
      'image',
      'button',
      'link',
      'embed',
      'collection-list',
    ]);
  });
});
