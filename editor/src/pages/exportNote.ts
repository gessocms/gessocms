import { t } from '../words';

/** What happened to the site after a setting was saved (`staticExport`). */
export function exportNote(result: unknown): string {
  if (result === 'ok') return t('pages.exportNote.saved_your_site_is_up');
  if (result === 'no_site') return t('pages.exportNote.saved_it_applies_when_you');
  return t('pages.exportNote.saved_but_the_site_could');
}
