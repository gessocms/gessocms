import type { Step } from './api';
import { t } from '../words';

/** Every export has another name for its things, so these are the ones of this site. */
export const STEPS: Record<Step, string> = {
  collection: t('imports.logic.collections'),
  field: t('imports.logic.fields'),
  file: t('imports.logic.pictures_and_files'),
  aside: t('imports.logic.drafts_that_make_room'),
  item: t('imports.logic.entries'),
  link: t('imports.logic.references_between_entries'),
  page: t('imports.logic.pages'),
  template: t('imports.logic.layouts'),
  list: t('imports.logic.list_pages'),
  home: t('imports.logic.start_page'),
  redirect: t('imports.logic.old_addresses'),
  look: t('imports.logic.menu_colors_and_fonts'),
  front: t('imports.logic.home_page'),
  form: t('imports.logic.forms'),
};
