import { useEffect, useState } from 'preact/hooks';
import { isRecord } from '../../state';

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
        const panel = isRecord(mod) ? mod.AiPanel : undefined;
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
  if (failed) return <p class="load-error" role="alert">Couldn't load AI.</p>;
  if (!Panel) return <p class="slot-label">AI</p>;
  return <Panel />;
}
