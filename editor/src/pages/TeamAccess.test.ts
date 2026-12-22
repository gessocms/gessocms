import { describe, expect, it } from 'vitest';
import { resetLink, withRole } from './TeamAccess';

describe('team access', () => {
  it('keeps the reset key out of what the browser sends', () => {
    const url = new URL(resetLink('https://cms.example', 'secret-key'));
    expect(url.pathname + url.search).toBe('/editor/?reset');
    expect(url.hash).toBe('#secret-key');
  });

  it('changes one role and keeps the rest', () => {
    expect(withRole(['owner'], 'editor', true)).toEqual(['owner', 'editor']);
    expect(withRole(['owner', 'editor'], 'owner', false)).toEqual(['editor']);
    expect(withRole(['owner'], 'owner', true)).toEqual(['owner']);
  });
});
