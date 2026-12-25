import { describe, expect, it } from 'vitest';
import { SCOPES } from './apiKeysWords';
import { canHave, kept, suggested, toggled, type Offer } from './scopes';

const offers: Offer[] = [
  { scope: 'content:read', allowed: true, fitsCollections: true },
  { scope: 'content:publish', allowed: false, fitsCollections: true },
  { scope: 'schema:read', allowed: true, fitsCollections: true },
  { scope: 'site:write', allowed: true, fitsCollections: false },
];

describe('what an API key may do', () => {
  it('starts with reading only', () => {
    expect(suggested(offers)).toEqual(['content:read', 'schema:read']);
  });

  it('leaves out what the role or the collections do not allow', () => {
    expect(offers.filter((one) => canHave(one, false)).map(({ scope }) => scope)).toEqual(['content:read', 'schema:read', 'site:write']);
    expect(kept(['content:read', 'site:write'], offers, true)).toEqual(['content:read']);
    expect(kept(['content:read', 'site:write'], offers, false)).toEqual(['content:read', 'site:write']);
  });

  it('ticks and clears', () => {
    expect(toggled(['a'], 'b')).toEqual(['a', 'b']);
    expect(toggled(['a', 'b'], 'a')).toEqual(['b']);
  });

  it('has words for every scope', () => {
    for (const words of Object.values(SCOPES)) expect(words.name && words.detail).toBeTruthy();
  });
});
