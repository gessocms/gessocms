import type { ComponentChildren } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { assisted } from '../assist/offer';
import { tabFromHash } from './hash';
import { TABS, type TabId } from './tabDefinitions';
import { t } from '../words';

export function Tabs({ panels }: { panels: Record<TabId, ComponentChildren> }) {
  const [tab, setTab] = useState<TabId>(() => tabFromHash(location.hash));
  // AI is no part of the tools for whoever has not set it up, except where a link leads to it.
  const tabs = TABS.filter(({ id }) => id !== 'ai' || tab === 'ai' || assisted());

  useEffect(() => {
    const onHash = () => setTab(tabFromHash(location.hash));
    addEventListener('hashchange', onHash);
    return () => removeEventListener('hashchange', onHash);
  }, []);

  const select = (id: TabId, focus = false) => {
    setTab(id);
    history.replaceState(null, '', '#' + id);
    if (focus) document.getElementById(`tab-${id}`)?.focus();
  };

  const onKeyDown = (e: KeyboardEvent) => {
    const i = tabs.findIndex((t) => t.id === tab);
    let next = -1;
    if (e.key === 'ArrowRight') next = (i + 1) % tabs.length;
    else if (e.key === 'ArrowLeft') next = (i - 1 + tabs.length) % tabs.length;
    else if (e.key === 'Home') next = 0;
    else if (e.key === 'End') next = tabs.length - 1;
    if (next < 0) return;
    e.preventDefault();
    select(tabs[next].id, true);
  };

  return (
    <>
      <div role="tablist" aria-label={t('shell.Tabs.inspector')} class="tabs" onKeyDown={onKeyDown}>
        {tabs.map((t) => (
          <button
            key={t.id}
            id={`tab-${t.id}`}
            role="tab"
            type="button"
            class={t.id === 'ai' ? 'tab tab-ai' : 'tab'}
            aria-selected={tab === t.id}
            aria-controls={`panel-${t.id}`}
            tabIndex={tab === t.id ? 0 : -1}
            onClick={() => select(t.id)}
          >
            {t.label}
          </button>
        ))}
      </div>
      {tabs.map((t) => (
        <section
          key={t.id}
          id={`panel-${t.id}`}
          role="tabpanel"
          aria-labelledby={`tab-${t.id}`}
          hidden={tab !== t.id}
          tabIndex={0}
          class="tabpanel"
        >
          {tab === t.id && panels[t.id]}
        </section>
      ))}
    </>
  );
}
