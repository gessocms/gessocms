import { t } from '../words';

/** What a page is called among `pages`: its title, with the address when another has the same. */
export function pageName<P extends { slug: string }>(page: P, pages: readonly P[], title: (page: P) => string): string {
  const name = title(page).trim() || t('pages.pageName.untitled_page');
  const same = (other: P) => other !== page && title(other).trim().toLowerCase() === title(page).trim().toLowerCase();
  return pages.some(same) ? `${name} · /${page.slug}` : name;
}
