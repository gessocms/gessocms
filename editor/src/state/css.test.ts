import { describe, expect, it } from 'vitest';
import { cssOk } from '../canvas/css';
import { createStore } from './edits';
import { findNode, hasValidProps, isCssValue, isStyleName } from './index';
import { applyPatch } from './patch';
import { fixturePage } from '../api/fixtures';
import data from '../../../crates/gesso-core/src/css_reject.json';

function payloads(): { rejectKeys: string[]; reject: string[]; accept: [string, string][] } {
  if (!data || typeof data !== 'object') throw new Error('css_reject.json');
  const rejectKeys = Reflect.get(data, 'rejectKeys');
  const reject = Reflect.get(data, 'reject');
  const accept = Reflect.get(data, 'accept');
  if (!Array.isArray(rejectKeys) || !Array.isArray(reject) || !Array.isArray(accept)) {
    throw new Error('css_reject.json');
  }
  const out: [string, string][] = [];
  for (const row of accept) {
    if (!Array.isArray(row) || typeof row[0] !== 'string' || typeof row[1] !== 'string') {
      throw new Error('css_reject.json');
    }
    out.push([row[0], row[1]]);
  }
  return {
    rejectKeys: rejectKeys.filter((x): x is string => typeof x === 'string'),
    reject: reject.filter((x): x is string => typeof x === 'string'),
    accept: out,
  };
}

describe('shared CSS payload list', () => {
  it('rejects every malicious value in the editor validator and canvas check', () => {
    const { reject, rejectKeys } = payloads();
    for (const raw of reject) {
      expect(isCssValue(raw), raw).toBe(false);
      expect(cssOk('color', raw), raw).toBe(false);
      expect(cssOk('background-color', raw), raw).toBe(false);
      for (const key of rejectKeys) {
        expect(cssOk(key, raw), `${key}=${raw}`).toBe(false);
      }
      expect(() =>
        applyPatch(fixturePage.root, [{ op: 'set_style', id: 'hero-title', prop: 'color', value: raw }]),
      ).toThrow();
    }
  });

  it('rejects all-caps, mixed and underscore keys', () => {
    for (const key of ['BACKGROUND-IMAGE', 'COLOR', 'BackGround-IMAGE', 'background_image', 'FONT_SIZE']) {
      expect(cssOk(key, 'url(//evil.test/x.png)'), key).toBe(false);
    }
  });

  it('rejects whitespace-only values', () => {
    expect(isCssValue(' ')).toBe(false);
    expect(cssOk('color', ' ')).toBe(false);
    expect(cssOk('color', '\t')).toBe(false);
    expect(cssOk('color', '   ')).toBe(false);
  });

  it('accepts the benign pairs', () => {
    for (const [prop, value] of payloads().accept) {
      expect(isCssValue(value), value).toBe(true);
      expect(isStyleName(prop), prop).toBe(true);
      if (!isStyleName(prop)) return;
      expect(cssOk(prop, value), `${prop}=${value}`).toBe(true);
      const s = createStore();
      s.load(structuredClone(fixturePage));
      s.apply([{ op: 'set_style', id: 'hero-title', prop, value }]);
      const style = findNode(s.getState().page!.root, 'hero-title')!.style;
      expect(style && Reflect.get(style, prop)).toBe(value);
    }
  });

  it('accepts a section or container anchor and rejects an invalid one', () => {
    expect(
      hasValidProps({ id: 's', kind: 'section', props: { anchor: 'pricing' }, children: [] }),
    ).toBe(true);
    expect(
      hasValidProps({
        id: 'c',
        kind: 'container',
        props: { gap: 8, anchor: 'faq' },
        children: [],
      }),
    ).toBe(true);
    expect(
      hasValidProps({ id: 's', kind: 'section', props: { anchor: '1bad' }, children: [] }),
    ).toBe(false);
  });

  it('does not treat unknown hyphen keys as style props', () => {
    expect(
      hasValidProps({ id: 's', kind: 'section', props: { position: 'fixed' }, children: [] }),
    ).toBe(false);
    expect(
      hasValidProps({
        id: 't',
        kind: 'text',
        props: { text: 'x', src: '//evil.test/a.png', href: '//evil.test' },
        children: [],
      }),
    ).toBe(false);
  });
});
