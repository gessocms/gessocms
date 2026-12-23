export type TabId = 'design' | 'content' | 'ai';
export const TABS: { id: TabId; label: string }[] = [
  { id: 'design', label: 'Design' },
  { id: 'content', label: 'Pages' },
  { id: 'ai', label: 'AI' },
];
