import { useLayoutEffect, useRef } from 'preact/hooks';
import { useRowInSight } from '../ui/Screen';
import { follow } from '../ui/route';
import type { Tab } from './menu';

/** The row that had the focus when its screen left, by its name. The next screen has the row again. */
let left = '';

/** The screens that belong together, as links in one row. `open` is the id of the one on screen. */
export function Parts({ label, tabs, open, small }: { label: string; tabs: Tab[]; open: string; small?: boolean }) {
  const row = useRef<HTMLElement>(null);
  useRowInSight(row, open);
  useLayoutEffect(() => {
    const box = row.current;
    if (left && left === label) box?.querySelector<HTMLElement>('[aria-current]')?.focus({ preventScroll: true });
    left = '';
    return () => {
      if (box?.contains(document.activeElement)) left = label;
    };
  }, []);
  if (tabs.length < 2) return null;
  return (
    <nav ref={row} class={small ? 'parts parts--small' : 'parts'} aria-label={label}>
      {tabs.map((tab) => <a key={tab.id} href={tab.url} aria-current={tab.id === open ? 'page' : undefined} onClick={follow}>{tab.label}</a>)}
    </nav>
  );
}
