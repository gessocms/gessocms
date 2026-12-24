import { useEffect, useState } from 'preact/hooks';
import { follow, useSearch } from '../ui/route';
import { t } from '../words';

/** Edits to items that an earlier tab left on this device are sent from any screen. Those that need a decision are named. */
export function LeftEdits() {
  const search = useSearch();
  const [desk, set] = useState<Pick<typeof import('../collections/ItemEditor'), 'stuck'>>();
  useEffect(() => {
    let left = false;
    try { left = Object.keys(localStorage).some(key => key.startsWith('gesso:qi:')); } catch { /* No storage, no edits. */ }
    if (!left) return;
    const url = './item.js';
    void (import.meta.env.DEV ? import('../collections/ItemEditor') : import(/* @vite-ignore */ url) as Promise<typeof import('../collections/ItemEditor')>)
      .then(async mod => { await mod.sweepItems(); set(mod); }).catch(() => {});
  }, []);
  // The writing screen says it by itself.
  const items = desk && !new URLSearchParams(search).has('item') ? desk.stuck('') : [];
  return items.length ? <p role="alert" class="left-edits">{t('pages.Library.your_changes_are_not_saved')} {items.map(({ page, name }, i) =>
    <>{i > 0 && ', '}<a key={page} href={'?item=' + encodeURIComponent(page)} onClick={follow}>{name || t('pages.Library.untitled')}</a></>)}</p> : null;
}
