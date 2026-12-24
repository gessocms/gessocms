/** Tabs of the Settings screen, with their labels. All but the first are for owners. */
export const SETTINGS_TABS = [
  ['Site settings', 'Site'],
  ['Mail', 'Mail'],
  ['Webhooks', 'Webhooks'],
  ['Preview links', 'Preview links'],
  ['Audit log', 'Audit log'],
  ['Backups', 'Backups'],
] as const;

export const SITE_TABS = [
  'Overview', 'Inbox', 'Analytics', 'Pages', 'Collections', 'Calendar', 'Forms', 'Import', 'Themes', 'Components', 'Navigation',
  'Marketplace', 'Plugins', 'Integrations', 'AI apps', 'AI settings', 'Team', 'Activity', 'Account',
];

/** The dashboard screen that an address names. `request`, `item` and `panel` are links in notification mail too. */
export function tabOf(search: string): string {
  const link = new URLSearchParams(search);
  if (link.has('request')) return 'Inbox';
  if (link.has('item') || link.has('collection')) return 'Collections';
  if (link.get('panel') === 'forms') return 'Forms';
  const tab = link.get('tab') ?? '';
  return SITE_TABS.includes(tab) || SETTINGS_TABS.some(([id]) => id === tab) ? tab : 'Overview';
}

export const tabUrl = (tab: string) => '?tab=' + encodeURIComponent(tab);
