import type { ComponentProps } from 'preact';
import { LoadError, startAgain, useScreen } from '../ui/loaded';
import { Skeleton } from '../ui/kit';
import { t } from '../words';

type Sides = typeof import('./BothSides');

/** Two states of a page beside each other. What draws them comes with the first look. */
export function Both(props: ComponentProps<Sides['default']>) {
  const { screen, failed } = useScreen<Sides>(() => {
    const url = './bothSides.js';
    return import.meta.env.DEV ? import('./BothSides') : import(/* @vite-ignore */ url);
  });
  if (failed) return <LoadError retry={startAgain}>{t('versions.history.versionFailed')}</LoadError>;
  return screen ? <screen.default {...props} /> : <Skeleton label={t('versions.history.loading')} />;
}
