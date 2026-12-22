import { useEffect, useState } from 'preact/hooks';
import { DEVICES, store, useDoc } from '../state';
import { loadPages } from './lazyPages';

type Actions = typeof import('../pages/entry');

/**
 * New and Publish live in assets/pages.js. This only mounts that entry.
 * Until it loads, the bar keeps the same disabled Publish button as before.
 */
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
  return View ? <View /> : <button type="button" class="publish" disabled>Publish</button>;
}

export function TopBar({ pageName }: { pageName: string }) {
  const device = useDoc((s) => s.device);
  useDoc((s) => s.page);
  const canUndo = store.canUndo();
  const canRedo = store.canRedo();
  return (
    <header class="topbar">
      <button class="wordmark home-link" aria-label="Dashboard" title="Dashboard" onClick={async () => {
        try {
          await globalThis.__gesso?.flushPersist();
          location.assign(location.pathname);
        } catch (e) {
          alert(e instanceof Error ? e.message : e);
        }
      }}>gesso<i /></button>
      <span class="page-name">{pageName}</span>
      {/* assets/saves.js draws the save status and who else is here. */}
      <span id="saves" class="saves" />
      <div class="history" role="group" aria-label="History">
        <button
          type="button"
          class="icon-btn"
          aria-label="Undo"
          title="Undo"
          aria-keyshortcuts="Control+Z Meta+Z"
          disabled={!canUndo}
          onClick={() => store.undo()}
        >
          <svg viewBox="0 0 16 16" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.2" aria-hidden="true">
            <path d="M4 7H12.5A2.5 2.5 0 0 1 15 9.5V11" />
            <path d="M6.5 4.5 4 7l2.5 2.5" />
          </svg>
        </button>
        <button
          type="button"
          class="icon-btn"
          aria-label="Redo"
          title="Redo"
          aria-keyshortcuts="Control+Shift+Z Control+Y Meta+Shift+Z"
          disabled={!canRedo}
          onClick={() => store.redo()}
        >
          <svg viewBox="0 0 16 16" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.2" aria-hidden="true">
            <path d="M12 7H3.5A2.5 2.5 0 0 0 1 9.5V11" />
            <path d="M9.5 4.5 12 7 9.5 9.5" />
          </svg>
        </button>
      </div>
      <div class="devices" role="group" aria-label="Canvas width">
        {DEVICES.map((d) => (
          <button
            key={d.id}
            type="button"
            class="icon-btn"
            aria-label={`${d.label} (${d.w}px)`}
            aria-pressed={device === d.id}
            title={`${d.label} ${d.w}px`}
            onClick={() => store.setDevice(d.id)}
          >
            <svg viewBox="0 0 16 16" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.2" aria-hidden="true">
              <path d={d.d} />
            </svg>
          </button>
        ))}
      </div>
      <PageActions />
    </header>
  );
}
