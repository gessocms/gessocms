// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { NODE_KINDS } from './kinds';
import { sanitizeInline } from './sanitize';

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

  it('keeps what else an edit may stand next to', () => {
    const kept = '<mark>a</mark><sub>b</sub> <a href="https://ex.com" rel="nofollow noopener" target="_blank">c</a>';
    expect(sanitizeInline(kept)).toBe(kept);
    expect(sanitizeInline('<a href="next/page">d</a>')).toBe('<a href="next/page">d</a>');
  });

  it('strips scripts, images, and event handlers with no raw HTML injection', () => {
    expect(sanitizeInline('<b onclick="alert(1)">x</b><script>alert(1)</script>')).toBe('<b>x</b>');
    expect(sanitizeInline('<img src=x onerror=alert(1)>')).toBe('');
    expect(sanitizeInline('<a href="javascript:alert(1)">x</a>')).toBe('<a>x</a>');
    expect(sanitizeInline('<div>para</div>')).toBe('para');
    expect(sanitizeInline('a < b & c')).toBe('a &lt; b &amp; c');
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
