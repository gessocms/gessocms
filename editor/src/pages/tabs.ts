/**
 * The names of the screens in addresses, also in those of mail that was sent, so
 * they never change. What people read for them is in settingsTabs.ts.
 */
export const SITE_SCREENS = [
  'Overview', 'Inbox', 'Analytics', 'Pages', 'Collections', 'Calendar', 'Forms', 'Import', 'Themes', 'Components', 'Navigation', 'Marketplace', 'Plugins', 'Integrations',
  'AI settings', 'Team', 'Activity', 'Account',
] as const;

/** Tabs of the Settings screen. All but the first are for owners. */
export const SETTINGS_SCREENS = ['Site settings', 'Mail', 'Webhooks', 'Audit log', 'Backups'] as const;
