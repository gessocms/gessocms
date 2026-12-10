import { useState } from 'preact/hooks';

const DEVICES = [
  { id: 'desktop', label: 'Desktop', w: 1280, d: 'M2 3h12v8H2zM6 14h4M8 11v3' },
  { id: 'tablet', label: 'Tablet', w: 768, d: 'M4 1.5h8v13H4zM7.5 12.5h1' },
  { id: 'mobile', label: 'Mobile', w: 375, d: 'M5 1.5h6v13H5zM7.5 12.5h1' },
] as const;

export function TopBar({ pageName }: { pageName: string }) {
  const [device, setDevice] = useState<(typeof DEVICES)[number]['id']>('desktop');
  return (
    <header class="topbar">
      <span class="wordmark" aria-label="gesso">gesso<i /></span>
      <span class="page-name">{pageName}</span>
      <div class="devices" role="group" aria-label="Canvas width">
        {DEVICES.map((d) => (
          <button
            key={d.id}
            type="button"
            class="icon-btn"
            aria-label={`${d.label} (${d.w}px)`}
            aria-pressed={device === d.id}
            title={`${d.label} ${d.w}px`}
            onClick={() => {
              setDevice(d.id);
              document.documentElement.style.setProperty('--canvas-width', `${d.w}px`);
            }}
          >
            <svg viewBox="0 0 16 16" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.2" aria-hidden="true">
              <path d={d.d} />
            </svg>
          </button>
        ))}
      </div>
      <button type="button" class="publish" disabled>Publish</button>
    </header>
  );
}
