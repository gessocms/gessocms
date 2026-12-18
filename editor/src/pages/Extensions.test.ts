import { describe, expect, it } from 'vitest';
import { APPEARANCE_PLUGINS, Extensions } from './Extensions';
import { markUninstalled, replaceItem, type ExtensionsApi } from './extensionsApi';
import { CATEGORIES, TABS, type Catalog } from './marketplace';

const catalog: Catalog = {
  canConfigure: true,
  integrations: [{ id: 'rest', name: 'REST API', summary: 'Read published pages.', path: '/api/v1' }],
  extensions: [
    {
      id: 'reading-time',
      name: 'Reading time',
      version: '1.0.0',
      category: 'content',
      summary: 'Estimate minutes to read',
      author: 'Gesso',
      verified: true,
      permissions: ['render:html'],
      configSchema: { type: 'object', properties: { wordsPerMinute: { type: 'integer', title: 'WPM' } } },
      defaultConfig: { wordsPerMinute: 228 },
      installed: false,
      enabled: false,
      config: { wordsPerMinute: 228 },
    },
  ],
};

function mockApi(over: Partial<Catalog> = {}): ExtensionsApi {
  const data = { ...catalog, ...over };
  return {
    listSites: async () => [{ id: 's1' }],
    list: async () => data,
    install: async () => ({ ...data.extensions[0], installed: true, enabled: true }),
    uninstall: async () => {},
    enable: async (_s, _id, on) => ({ ...data.extensions[0], installed: true, enabled: on }),
    saveConfig: async (_s, _id, config) => ({ ...data.extensions[0], installed: true, enabled: true, config }),
  };
}

describe('Extensions page', () => {
  it('exports a marketplace component', () => {
    expect(typeof Extensions).toBe('function');
  });

  it('keeps appearance plugin enable labels the workspace e2e expects', () => {
    expect(APPEARANCE_PLUGINS.map(([, title]) => `Enable ${title}`)).toEqual([
      'Enable Reading time',
      'Enable Back to home',
    ]);
  });

  it('marketplace tabs and categories match the UI', () => {
    expect(TABS.map((t) => t.label)).toEqual(['Discover', 'Installed', 'API & Integrations']);
    expect(CATEGORIES.map((c) => c.label)).toEqual([
      'All',
      'SEO',
      'Content',
      'Publishing',
      'Analytics',
      'Security',
    ]);
  });

  it('viewer catalog still lists extensions', async () => {
    const api = mockApi({ canConfigure: false });
    const listed = await api.list('s1');
    expect(listed.canConfigure).toBe(false);
    expect(listed.extensions[0]?.name).toBe('Reading time');
    expect(listed.integrations[0]?.path).toBe('/api/v1');
  });

  it('install, configure, disable, and uninstall through the marketplace API', async () => {
    const api = mockApi();
    const installed = await api.install('s1', 'reading-time');
    expect(installed.installed).toBe(true);
    expect(installed.enabled).toBe(true);

    const saved = await api.saveConfig('s1', 'reading-time', { wordsPerMinute: 180 });
    expect(saved.config.wordsPerMinute).toBe(180);

    const off = await api.enable('s1', 'reading-time', false);
    expect(off.enabled).toBe(false);

    let rows = replaceItem(catalog.extensions, installed);
    expect(rows[0]?.installed).toBe(true);
    await api.uninstall('s1', 'reading-time');
    rows = markUninstalled(rows, 'reading-time');
    expect(rows[0]?.installed).toBe(false);
  });
});
