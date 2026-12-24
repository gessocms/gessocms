// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import cases from '../../../crates/gesso-render/tests/canvas_cases.json';
import styles from '../../../crates/gesso-core/src/styles.json';
import cssSource from '../../../crates/gesso-core/src/css.rs?raw';
import { cssOk } from './css';
import { embedOf } from './embed';
import { FRAME_HTML, FRAME_SCRIPT, FRAME_STYLE } from './frame';
import { sanitizeInline } from './sanitize';
import { publishedUrl } from './url';

const rows = (list: unknown[][]) => list.map((row) => [String(row[0]), row[1]] as const);

// gesso-render checks the same file, so the canvas cannot drift from the published page.
describe('the canvas follows gesso-render', () => {
  it('links, images and embeds to the same addresses', () => {
    for (const [raw, kept] of rows(cases.links)) expect(publishedUrl(raw), raw).toBe(kept ? raw.trim() : '');
    for (const [raw, kept] of rows(cases.images)) expect(publishedUrl(raw, true), raw).toBe(kept ? raw.trim() : '');
    for (const [raw, provider] of rows(cases.embeds)) expect(embedOf(raw)?.provider ?? null, raw).toBe(provider);
  });

  it('keeps the rich text tags that publish', () => {
    for (const [raw, html] of rows(cases.rich)) expect(sanitizeInline(raw), raw).toBe(html);
  });

  it('accepts every style property that publishes, at every width', () => {
    for (const [prop, about] of Object.entries(styles)) {
      for (const at of ['', 'tablet:', 'mobile:']) {
        expect(cssOk(at + prop, '0'), at + prop).toBe(true);
        for (const state of ['hover:', 'focus:']) expect(cssOk(at + state + prop, '0'), at + state + prop).toBe('states' in about);
      }
    }
    for (const key of ['content', 'behavior', 'desktop:color', 'tablet:mobile:color', 'mobile:', '-color', 'dark:color', 'hover:mobile:color']) {
      expect(cssOk(key, '0'), key).toBe(false);
    }
  });

  it('switches styles at the published widths', () => {
    for (const name of ['TABLET', 'MOBILE']) {
      const px = new RegExp(name + '_MAX_PX: u32 = (\\d+)').exec(cssSource)?.[1];
      expect(px).toBeDefined();
      expect(FRAME_SCRIPT).toContain(`(max-width:${px}px)`);
    }
  });

  it('is a static document with one style, one script and no page content', () => {
    expect(FRAME_HTML).toContain('<style>' + FRAME_STYLE + '</style>');
    expect(FRAME_HTML).toContain('<script>' + FRAME_SCRIPT + '</script>');
    expect(FRAME_HTML.match(/<(script|style)/g)).toHaveLength(2);
    expect(FRAME_HTML).not.toMatch(/ style=|prompt\(/);
  });
});
