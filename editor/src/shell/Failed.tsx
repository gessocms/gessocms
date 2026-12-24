import { t } from '../words';

/** The box of `ui/loaded`, for the first script: something did not come, and here is the way to ask again. */
export function Failed({ children, retry }: { children: string; retry: () => void }) {
  return (
    <p class="load-problem load-failed" role="alert">
      <span>{children}</span> <button type="button" class="g-button" onClick={retry}>{t('ui.loaded.try_again')}</button>
    </p>
  );
}
