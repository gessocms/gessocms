import { useEffect, useState } from 'preact/hooks';
import { t } from '../../words';

type Panel = typeof import('./AiPanel').AiPanel;

function isPanel(v: unknown): v is Panel {
  return typeof v === 'function';
}

/** On-demand AI tab. Production loads assets/ai.js by URL. */
export function AiSlot() {
  const [Panel, setPanel] = useState<Panel | null>(null);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    let live = true;
    const url = './ai.js';
    const load = (): Promise<unknown> =>
      import.meta.env.DEV ? import('./AiPanel') : import(/* @vite-ignore */ url);
    load().then(
      (mod) => {
        if (!live) return;
        const panel = mod && typeof mod === 'object' && 'AiPanel' in mod ? mod.AiPanel : undefined;
        if (isPanel(panel)) setPanel(() => panel);
        else setFailed(true);
      },
      () => {
        if (live) setFailed(true);
      },
    );
    return () => {
      live = false;
    };
  }, []);
  if (failed) return <p class="load-error" role="alert">{t('panels.ai.AiSlot.couldnt_load_ai')}</p>;
  if (!Panel) return <p class="slot-label">{t('panels.ai.AiSlot.ai')}</p>;
  return <Panel />;
}
