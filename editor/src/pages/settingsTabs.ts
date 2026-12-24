/**
 * What people read for each screen. The names before the colon are in addresses,
 * also those of mail that was sent, so they never change.
 */
export const SITE_TABS: Record<string, string> = {
  Overview: 'Overview',
  Inbox: 'Inbox',
  Analytics: 'Analytics',
  Pages: 'Pages',
  Collections: 'Collections',
  Calendar: 'Calendar',
  Forms: 'Forms',
  Import: 'Import',
  Themes: 'Themes',
  Components: 'Shared parts',
  Navigation: 'Navigation',
  Marketplace: 'Marketplace',
  Plugins: 'Plugins',
  Integrations: 'Integrations',
  'AI settings': 'AI settings',
  Team: 'Team',
  Activity: 'Activity',
  Account: 'Account',
};

/** Tabs of the Settings screen, with their name in full. All but the first are for owners. */
export const SETTINGS_TABS: Record<string, string> = {
  'Site settings': 'Site settings',
  Mail: 'Mail',
  Webhooks: 'Webhooks',
  'Audit log': 'Audit log',
  Backups: 'Backups',
};

export const tabLabel = (tab: string): string => SITE_TABS[tab] ?? SETTINGS_TABS[tab] ?? tab;

/** The dashboard screen that an address names. `request`, `item` and `panel` are links in notification mail too. */
export function tabOf(search: string): string {
  const link = new URLSearchParams(search);
  if (link.has('request')) return 'Inbox';
  if (link.has('item') || link.has('collection')) return 'Collections';
  if (link.get('panel') === 'forms') return 'Forms';
  const tab = link.get('tab') ?? '';
  return Object.hasOwn(SITE_TABS, tab) || Object.hasOwn(SETTINGS_TABS, tab) ? tab : 'Overview';
}

export const tabUrl = (tab: string) => '?tab=' + encodeURIComponent(tab);
