import { useEffect, useState } from 'preact/hooks';
import { t } from '../../words';

type DesignFn = typeof import('./DesignPanel').DesignPanel;

export function DesignSlot() {
  const [Panel, setPanel] = useState<DesignFn | null>(null);
  useEffect(() => {
    const url = './design.js';
    const load = (): Promise<{ DesignPanel: DesignFn }> =>
      import.meta.env.DEV ? import('./DesignPanel') : import(/* @vite-ignore */ url);
    void load().then((m) => setPanel(() => m.DesignPanel));
  }, []);
  return Panel ? <Panel /> : <p class="slot-label">{t('panels.design.DesignSlot.design')}</p>;
}
