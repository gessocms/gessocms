import { useState } from 'preact/hooks';
import { t } from '../words';

type Dialog = typeof import('./VersionsDialog');

/**
 * The only code of the history in the initial bundle: a button that loads the dialog
 * (assets/versions.js) by URL the first time it is clicked.
 */
export function VersionsButton({ onRestored }: Pick<import('./VersionsDialog').VersionsProps, 'onRestored'>) {
  const [Open, setOpen] = useState<Dialog['VersionsDialog'] | null>(null);
  const url = './versions.js';
  const show = () =>
    (import.meta.env.DEV ? import('./VersionsDialog') : import(/* @vite-ignore */ url)).then(
      (m: Dialog) => setOpen(() => m.VersionsDialog),
      () => {},
    );
  return (
    <>
      <button type="button" class="icon-btn" title={t('versions.Trigger.history')} onClick={show}>
        {t('versions.Trigger.history')}
      </button>
      {Open && <Open onClose={() => setOpen(null)} onRestored={onRestored} />}
    </>
  );
}
