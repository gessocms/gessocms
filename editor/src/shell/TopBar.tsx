import { DEVICES, store, useDoc } from '../state';

export function TopBar({ pageName }: { pageName: string }) {
  const device = useDoc((s) => s.device);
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
            onClick={() => store.setDevice(d.id)}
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
