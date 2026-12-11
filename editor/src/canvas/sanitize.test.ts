import { describe, expect, it } from 'vitest';
import { FRAME_SCRIPT, FRAME_SRCDOC, FRAME_STYLE } from './frame';
import { NODE_KINDS } from './kinds';
import { safeUrl } from './sanitize';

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

describe('FRAME_SRCDOC', () => {
  it('injects the tested safeUrl and cssOk into the iframe boot script', () => {
    expect(FRAME_SRCDOC).toContain('function bootCanvas');
    expect(FRAME_SRCDOC).toContain('function safeUrl');
    expect(FRAME_SRCDOC).toContain('function cssOk');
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
      'collection-list',
    ]);
  });
});
