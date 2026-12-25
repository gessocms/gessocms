import type { ComponentChildren } from 'preact';
import { messageOf } from '../api/message';
import { t } from '../words';
import { inSettings, NoAnswer } from './talk';

/** Why there is no answer, with the way to the settings when it lies there. */
export function Trouble({ cause, children }: { cause: unknown; children?: ComponentChildren }) {
  return (
    <p class="load-problem" role="alert">
      <span>{messageOf(cause)}</span>{' '}
      {cause instanceof NoAnswer && inSettings(cause.code)
        ? <a class="g-button g-button--secondary" href="?tab=AI%20settings">{t('assist.Trouble.settings')}</a>
        : children}
    </p>
  );
}
