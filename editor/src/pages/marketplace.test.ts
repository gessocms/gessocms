import { describe, expect, it } from 'vitest';
import {
  configValue,
  INITIAL,
  isCatalog,
  isExtensionItem,
  matches,
  official,
  reduce,
  schemaFields,
  visible,
  type ExtensionItem,
} from './marketplace';

const item = (over: Partial<ExtensionItem> = {}): ExtensionItem => ({
  id: 'reading-time',
  name: 'Reading time',
  version: '1.0.0',
  category: 'content',
  summary: 'Estimate minutes to read',
  author: 'Gesso',
  verified: true,
  permissions: ['render:html'],
  configSchema: {
    type: 'object',
    properties: {
      wordsPerMinute: { type: 'integer', title: 'Words per minute', minimum: 60, maximum: 400 },
    },
  },
  defaultConfig: { wordsPerMinute: 228 },
  installed: false,
  enabled: false,
  config: { wordsPerMinute: 228 },
  ...over,
});

describe('marketplace filter', () => {
  it('matches name, summary, id and category', () => {
    const ext = item();
    expect(matches(ext, '', 'all')).toBe(true);
    expect(matches(ext, 'read', 'all')).toBe(true);
    expect(matches(ext, 'minutes', 'all')).toBe(true);
    expect(matches(ext, 'reading-time', 'all')).toBe(true);
    expect(matches(ext, 'read', 'seo')).toBe(false);
    expect(matches(ext, 'zzz', 'content')).toBe(false);
  });

  it('installed tab hides catalog-only items', () => {
    const installed = item({ id: 'home-link', name: 'Home link', installed: true });
    const listed = [item(), installed];
    expect(visible(listed, INITIAL).map((e) => e.id)).toEqual(['reading-time', 'home-link']);
    const installedTab = reduce(INITIAL, { type: 'tab', tab: 'installed' });
    expect(visible(listed, installedTab).map((e) => e.id)).toEqual(['home-link']);
  });

  it('selecting an extension opens installed', () => {
    const next = reduce(INITIAL, { type: 'select', id: 'rss-feed' });
    expect(next.tab).toBe('installed');
    expect(next.selectedId).toBe('rss-feed');
  });
});

describe('schema and guards', () => {
  it('reads config fields from JSON Schema', () => {
    const fields = schemaFields(item().configSchema);
    expect(fields).toEqual([
      { key: 'wordsPerMinute', title: 'Words per minute', type: 'integer', minimum: 60, maximum: 400 },
    ]);
    expect(configValue(item().config, fields[0])).toBe(228);
  });

  it('official is verified Gesso', () => {
    expect(official(item())).toBe(true);
    expect(official(item({ author: 'Other' }))).toBe(false);
  });

  it('accepts a catalog payload and rejects a bad item', () => {
    const ext = item();
    expect(isExtensionItem(ext)).toBe(true);
    expect(isCatalog({ extensions: [ext], integrations: [], canConfigure: true })).toBe(true);
    expect(isExtensionItem({ ...ext, category: 'widgets' })).toBe(false);
    expect(isCatalog({ extensions: [ext], integrations: [], canConfigure: 'yes' })).toBe(false);
  });
});
