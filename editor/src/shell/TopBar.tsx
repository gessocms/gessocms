import { messageOf } from '../api/message';
import { useEffect, useState } from 'preact/hooks';
import { store, useDoc } from '../state';
import { loadPages } from './lazyPages';
import { t } from '../words';

type Actions = typeof import('../pages/entry');

/** What goes on with the page lives in assets/pages.js. Until it is there, its room stays free, so nothing moves. */
function PageActions() {
  const [View, setView] = useState<Actions['PageActions'] | null>(null);
  useEffect(() => {
    let live = true;
    loadPages().then(
      (m) => {
        if (live) setView(() => m.PageActions);
      },
      () => {},
    );
    return () => {
      live = false;
    };
  }, []);
  return View ? <View /> : <i class="actions-soon" />;
}

const step = (name: string, keys: string, can: boolean, go: () => void, line: string) => (
  <button type="button" class="icon-btn" aria-label={name} title={name} aria-keyshortcuts={keys} disabled={!can} onClick={go}>
    <svg viewBox="0 0 16 16" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.2" aria-hidden="true"><path d={line} /></svg>
  </button>
);

export function TopBar({ pageName }: { pageName: string }) {
  useDoc((s) => s.page);
  /** The page that led to this shared part. */
  const from = new URLSearchParams(location.search).get('from');
  const back = from ? t('shell.TopBar.back_to_the_page') : t('shell.TopBar.dashboard');
  return (
    <header class="topbar">
      <button class="home-link" aria-label={back} title={back} onClick={async () => {
        try {
          await globalThis.__gesso?.flushPersist();
          location.assign(location.pathname + (from ? '?page=' + encodeURIComponent(from) : ''));
        } catch (e) {
          alert(messageOf(e));
        }
      }}>
        <svg viewBox="0 0 16 16" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.4" aria-hidden="true"><path d="M10 3 5 8l5 5" /></svg>
      </button>
      <h1 class="page-name">{pageName}</h1>
      {/* assets/saves.js draws the save status and who else is here. */}
      <span id="saves" class="saves" />
      <div class="history" role="group" aria-label={t('shell.TopBar.history')}>
        {step(t('shell.TopBar.undo'), t('shell.TopBar.controlz_metaz'), store.canUndo(), () => store.undo(), 'M4 7H12.5A2.5 2.5 0 0 1 15 9.5V11M6.5 4.5 4 7l2.5 2.5')}
        {step(t('shell.TopBar.redo'), t('shell.TopBar.controlshiftz_controly_metashiftz'), store.canRedo(), () => store.redo(), 'M12 7H3.5A2.5 2.5 0 0 0 1 9.5V11M9.5 4.5 12 7 9.5 9.5')}
      </div>
      <PageActions />
    </header>
  );
}
