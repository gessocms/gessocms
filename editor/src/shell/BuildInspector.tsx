import type { ComponentChildren, ComponentType } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { AiSlot } from '../panels/ai/AiSlot';
import { DesignSlot } from '../panels/design/DesignSlot';
import { useDoc } from '../state';
import { can } from '../state/role';
import { LoadError, startAgain, Within } from '../ui/loaded';
import { Tabs } from './Tabs';
import { t } from '../words';

function isPanel(v: unknown): v is ComponentType {
  return typeof v === 'function';
}

/** On-demand Pages tab. Production loads assets/content.js by URL, like sign-in. */
function ContentSlot() {
  const [Panel, setPanel] = useState<ComponentType | null>(null);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    let live = true;
    const url = './content.js';
    const load = (): Promise<unknown> =>
      import.meta.env.DEV ? import('../panels/content/ContentPanel') : import(/* @vite-ignore */ url);
    load().then(
      (mod) => {
        if (!live) return;
        const panel = mod && typeof mod === 'object' && 'ContentPanel' in mod ? mod.ContentPanel : undefined;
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
  if (failed) return <p class="load-error" role="alert">{t('shell.BuildInspector.couldnt_load_your_pages')}</p>;
  if (!Panel) return <p class="slot-label">{t('shell.BuildInspector.pages')}</p>;
  return <Panel />;
}

/** A panel that breaks on one block works again on the next. */
function Safe({ children }: { children: ComponentChildren }) {
  const at = useDoc((s) => s.selection) ?? '';
  return <Within at={at} instead={<LoadError retry={startAgain}>{t('shell.BuildInspector.broke')}</LoadError>}>{children}</Within>;
}

export function BuildInspector() {
  // Whoever may not change the design still gets suggestions here.
  if (!can('design')) return <div class="tabpanel"><Safe><AiSlot /></Safe></div>;
  return <Tabs panels={{ design: <Safe><DesignSlot /></Safe>, content: <Safe><ContentSlot /></Safe>, ai: <Safe><AiSlot /></Safe> }} />;
}
