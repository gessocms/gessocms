import { follow } from '../ui/route';
import type { Tab } from './menu';

/** The screens that belong together, as links in one row. `open` is the id of the one on screen. */
export function Parts({ label, tabs, open, small }: { label: string; tabs: Tab[]; open: string; small?: boolean }) {
  if (tabs.length < 2) return null;
  return (
    <nav class={small ? 'parts parts--small' : 'parts'} aria-label={label}>
      {tabs.map((tab) => <a key={tab.id} href={tab.url} aria-current={tab.id === open ? 'page' : undefined} onClick={follow}>{tab.label}</a>)}
    </nav>
  );
}
