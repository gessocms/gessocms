/** What happened to the site after a setting was saved (`staticExport`). */
export function exportNote(result: unknown): string {
  if (result === 'ok') return 'Saved. Your site is up to date.';
  if (result === 'no_site') return 'Saved. It applies when you publish your first page.';
  return 'Saved, but the site could not be rebuilt. Publish a page to try again.';
}
