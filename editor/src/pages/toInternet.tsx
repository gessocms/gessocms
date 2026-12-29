import { useState } from 'preact/hooks';
import { Button } from '../ui/controls';
import { t } from '../words';

/** Opens the two ways to visitors, for a site that only this computer can open. */
export function ToInternet({ quiet }: { quiet?: boolean }) {
  const [failed, fail] = useState(false);
  const open = () => {
    const url = './internet.js';
    void (import.meta.env.DEV ? import('./Internet') : import(/* @vite-ignore */ url) as Promise<typeof import('./Internet')>).then(({ show }) => { fail(false); show(); }, () => fail(true));
  };
  return <>
    <Button variant={quiet ? 'ghost' : 'secondary'} aria-haspopup="dialog" onClick={open}>{t('pages.start.to_internet')}</Button>
    {failed && <span role="alert"> {t('pages.start.failed')}</span>}
  </>;
}
