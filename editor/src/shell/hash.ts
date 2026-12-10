export type TabId = 'design' | 'content' | 'ai';
export const TABS: { id: TabId; label: string }[] = [
  { id: 'design', label: 'Design' },
  { id: 'content', label: 'Content' },
  { id: 'ai', label: 'AI' },
];

export function tabFromHash(hash: string): TabId {
  const h = hash.replace(/^#/, '');
  return TABS.find((t) => t.id === h)?.id ?? 'design';
}
