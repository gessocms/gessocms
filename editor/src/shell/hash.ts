import { TABS, type TabId } from './tabDefinitions';

export function tabFromHash(hash: string): TabId {
  const h = hash.replace(/^#/, '');
  return TABS.find((t) => t.id === h)?.id ?? 'design';
}
