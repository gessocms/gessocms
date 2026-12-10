import { describe, expect, it } from 'vitest';
import { cssOk } from '../canvas/css';
import { applyPatch, createStore, findNode, hasValidProps, isCssValue, isStyleName } from './index';
import { fixturePage } from '../api/fixtures';
import data from '../../../crates/gesso-core/src/css_reject.json';

function payloads(): { reject: string[]; accept: [string, string][] } {
  if (!data || typeof data !== 'object') throw new Error('css_reject.json');
  const reject = Reflect.get(data, 'reject');
  const accept = Reflect.get(data, 'accept');
  if (!Array.isArray(reject) || !Array.isArray(accept)) throw new Error('css_reject.json');
  const out: [string, string][] = [];
  for (const row of accept) {
    if (!Array.isArray(row) || typeof row[0] !== 'string' || typeof row[1] !== 'string') {
      throw new Error('css_reject.json');
    }
    out.push([row[0], row[1]]);
  }
  return { reject: reject.filter((x): x is string => typeof x === 'string'), accept: out };
}

describe('shared CSS payload list', () => {
  it('rejects every malicious value in the editor validator and canvas check', () => {
    for (const raw of payloads().reject) {
      expect(isCssValue(raw), raw).toBe(false);
      expect(cssOk('color', raw), raw).toBe(false);
      expect(cssOk('background-color', raw), raw).toBe(false);
      expect(() =>
        applyPatch(fixturePage.root, [{ op: 'set', id: 'hero-title', prop: 'color', value: raw }]),
      ).toThrow();
    }
  });

  it('accepts the benign pairs', () => {
    for (const [prop, value] of payloads().accept) {
      expect(isCssValue(value), value).toBe(true);
      expect(isStyleName(prop), prop).toBe(true);
      if (!isStyleName(prop)) return;
      expect(cssOk(prop, value), `${prop}=${value}`).toBe(true);
      const s = createStore();
      s.load(structuredClone(fixturePage));
      s.apply([{ op: 'set', id: 'hero-title', prop, value }]);
      expect(Reflect.get(findNode(s.getState().page!.root, 'hero-title')!.props, prop)).toBe(value);
    }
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
