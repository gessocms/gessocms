import { useEffect, useRef, useState } from 'preact/hooks';
import { Icon } from '../collections/Icon';
import { follow } from '../ui/route';
import { tabUrl } from './settingsTabs';
import type { Entry } from './menu';
import { t } from '../words';

const ICONS: Record<string, string> = {
  Overview: 'M4 11l8-7 8 7v9h-5v-6H9v6H4z',
  post: 'M5 3h14v18H5z M8.5 8h7 M8.5 12h7 M8.5 16h4',
  More: 'M4 5h16 M4 10h16 M4 15h16 M4 20h9',
  Pages: 'M6 3h8l4 4v14H6z M14 3v4h4',
  Media: 'M3 5h18v14H3z M9 11a1.6 1.6 0 1 0-.01 0 M4 18l6-5 4 3 3-2.5 4 3.5',
  Forms: 'M4 4h16v12h-9l-5 4v-4H4z',
  Themes: 'M12 3a9 9 0 1 0 0 18c2.5 0 1-3 2-4.5s7 .5 7-4.5a9 9 0 0 0-9-9z M8 10h.01 M12 7h.01 M16 10h.01',
  'Head office': 'M4 21V5l8-3v19 M12 8h8v13 M2 21h20 M7 8h2 M7 12h2 M7 16h2 M15 12h2 M15 16h2',
  'Other sites': 'M3 4h13v10H3z M8 18h13V8 M3 8h13',
  Locations: 'M12 21s-6-5.5-6-11a6 6 0 1 1 12 0c0 5.5-6 11-6 11z M14 10a2 2 0 1 1-4 0 2 2 0 0 1 4 0',
  Navigation: 'M4 6h16 M4 12h16 M4 18h10',
  'Site settings': 'M3 8h8m6 0h4 M3 16h3m6 0h9 M17 8a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0 M12 16a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0',
};

/** The menu beside every screen. On a phone it opens above the bar at the bottom. */
export function SideMenu({ entries, open, site, name, unread }: { entries: Entry[]; open: string; site: string; name: string; unread: number }) {
  const [expanded, expand] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const nav = useRef<HTMLElement>(null);
  useEffect(() => {
    if (!expanded) return;
    nav.current?.querySelector('a')?.focus();
    const outside = (event: Event) => {
      if (!box.current?.contains(event.target as Element)) expand(false);
    };
    const escape = (event: KeyboardEvent) => {
      if (event.key !== 'Escape') return;
      expand(false);
      button.current?.focus();
    };
    document.addEventListener('pointerdown', outside);
    document.addEventListener('focusin', outside);
    document.addEventListener('keydown', escape);
    return () => {
      document.removeEventListener('pointerdown', outside);
      document.removeEventListener('focusin', outside);
      document.removeEventListener('keydown', escape);
    };
  }, [expanded]);
  const link = (id: string, label: string, url: string, mark: preact.ComponentChildren, count = 0) => (
    <a key={id} href={url} aria-current={open === id ? 'page' : undefined} title={label}
      onClick={(event) => {
        follow(event);
        if (event.defaultPrevented) expand(false);
      }}>
      {mark}
      <span class="nav-label">{label}</span>
      {count > 0 && <span class="nav-count">{count > 99 ? '99+' : count}<span class="sr-only"> {t('pages.menu.new')}</span></span>}
    </a>
  );
  const one = ({ id, label, url, icon, count }: Entry) => link(id, label, url, <Icon path={ICONS[icon]} />, id === 'Forms' ? unread : count);
  const foot = entries.filter(({ id }) => id === 'settings');
  // On a phone, what people write is one tap away.
  const near = [entries.find(({ icon }) => icon === 'post'), entries.find(({ id }) => id === 'Pages')].filter((entry) => !!entry);
  return (
    <div class="side" ref={box}>
      <div class="foot-bar">
        <nav aria-label={t('pages.menu.near')}>{near.map(one)}</nav>
        <button ref={button} type="button" aria-expanded={expanded} aria-controls="site-nav" onClick={() => expand(!expanded)}>
          <Icon path={expanded ? 'M6 6l12 12 M18 6L6 18' : ICONS.Navigation} size={18} /> {t('pages.menu.go_to')}
          {unread > 0 && !expanded && <span class="nav-dot"><span class="sr-only">{t('pages.waiting.messages', { count: unread, number: unread })}</span></span>}
        </button>
      </div>
      <nav id="site-nav" class="site-nav" ref={nav} aria-label={t('pages.menu.go_to')} data-open={expanded || undefined}>
        <p class="site-id" title={site}>{site}</p>
        {entries.filter((entry) => !foot.includes(entry)).map(one)}
        <div class="nav-bottom">
          {foot.map(one)}
          {link('Account', name || t('pages.settingsTabs.account'), tabUrl('Account'), <span class="avatar" aria-hidden="true">{(Array.from(name)[0] ?? 'A').toUpperCase()}</span>)}
        </div>
      </nav>
    </div>
  );
}
