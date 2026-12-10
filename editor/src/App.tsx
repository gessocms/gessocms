import { useState } from 'preact/hooks';

type Tab = 'design' | 'content' | 'ai';
const TABS: { id: Tab; label: string }[] = [
  { id: 'design', label: 'Design' },
  { id: 'content', label: 'Content' },
  { id: 'ai', label: 'AI' },
];

// Shell only: top bar, layers, canvas, right panel with three tabs.
// Each region is owned by its own issue; see docs/ROADMAP.md.
export function App() {
  const [tab, setTab] = useState<Tab>('design');
  return (
    <div class="shell">
      <header class="topbar">
        <span class="wordmark">gesso<i /></span>
      </header>
      <aside class="layers" aria-label="Layers" />
      <main class="canvas" aria-label="Canvas" />
      <aside class="panel" aria-label="Inspector">
        <div role="tablist" class="tabs">
          {TABS.map((t) => (
            <button
              role="tab"
              aria-selected={tab === t.id}
              onClick={() => setTab(t.id)}
            >
              {t.label}
            </button>
          ))}
        </div>
        <section role="tabpanel" aria-label={tab} />
      </aside>
    </div>
  );
}
