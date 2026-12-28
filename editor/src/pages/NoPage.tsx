import type { ComponentType } from 'preact';
import { t } from '../words';

/** Trying again helps with neither, so here is where the other pages are. */
function NoPage({ text }: { text: string }) {
  return (
    <main>
      <p class="load-problem load-failed" role="alert">
        <span>{text}</span> <a class="g-button" href="/editor/?tab=Pages">{t('pages.NoPage.all_pages')}</a>
      </p>
    </main>
  );
}

const Gone = () => <NoPage text={t('pages.NoPage.gone')} />;
const Outside = () => <NoPage text={t('pages.NoPage.outside')} />;

/** What to show for a page that never opens, however often it is asked for. `cause` has the status as its text. */
export function neverOpens(cause: unknown): ComponentType | undefined {
  const status = (cause as { message?: string } | undefined)?.message;
  return status === '404' ? Gone : status === '403' ? Outside : undefined;
}
