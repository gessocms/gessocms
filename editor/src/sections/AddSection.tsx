import type { ComponentType } from 'preact';
import { useState } from 'preact/hooks';
import type { Node, NodeId } from '../state/types';
import { t } from '../words';
import { Sign } from '../layers/Sign';

interface Props {
  root: Node;
  selection: NodeId | null;
  site: string;
  /** For writing: goes to the first block of it that has words. Without this the section itself is selected. */
  onAdded?: (id: NodeId) => void;
  class?: string;
}

export const loadChooser = (): Promise<typeof import('./Chooser')> => {
  const url = './sections.js';
  return import.meta.env.DEV ? import('./Chooser') : import(/* @vite-ignore */ url);
};

/** Opens the ready-made sections, which come with their own file. */
export function AddSection({ class: look, ...props }: Props) {
  const [Chooser, open] = useState<ComponentType<Props & { close: () => void }> | null>(null);
  const [failed, fail] = useState(false);
  const load = () => {
    fail(false);
    loadChooser().then((m) => open(() => m.Chooser), () => fail(true));
  };
  return (
    <>
      <button type="button" class={look} aria-haspopup="dialog" onClick={load}><Sign kind="add" />{t('sections.AddSection.add_a_section')}</button>
      {failed && <p role="alert">{t('sections.AddSection.couldnt_load_the_sections_try')}</p>}
      {Chooser && <Chooser {...props} close={() => open(null)} />}
    </>
  );
}
