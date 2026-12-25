import { useEffect, useState } from 'preact/hooks';
import { request } from '../api/request';
import { PagePreview } from '../canvas/PagePreview';
import { pageName } from '../pages/pageName';
import type { Page } from '../state/types';
import { Select } from '../ui/controls';
import { Empty, Skeleton } from '../ui/kit';
import { LoadError, useLoaded } from '../ui/loaded';
import type { Names } from './names';
import { listPages, mainPage } from './shown';
import { t } from '../words';

/** A page of the site in the look that is being made, before visitors get it. */
export function LookPreview({ page, choose, canvas, tries, names, changed, offline }: {
  page: string | undefined;
  choose: (page: string) => void;
  /** What surrounds the page in the draft. Absent until the server has worked it out. */
  canvas: Record<string, unknown> | undefined;
  /** Whether to wait for it. Who may not change the look sees the page as it is. */
  tries: boolean;
  changed: boolean;
  /** The names of the draft, once the site has a dark mode. */
  names?: Names;
  offline: boolean;
}) {
  const [phone, setPhone] = useState(() => innerWidth < 640);
  const [dark, setDark] = useState(false);
  const pages = useLoaded(listPages, []);
  const tree = useLoaded(async (signal) => (page ? request<Pick<Page, 'root' | 'standing'>>('/pages/' + encodeURIComponent(page), { signal }) : null), [page]);
  useEffect(() => {
    const main = pages.value && mainPage(pages.value);
    if (!page && main) choose(main);
  }, [pages.value]);
  const list = pages.value;
  if (list && !list.length) return <aside class="look-preview"><Empty title={t('look.LookPreview.no_page_to_show_yet')}>{t('look.LookPreview.make_a_page_and_it')}</Empty></aside>;
  const failed = pages.error ? pages : tree.error ? tree : undefined;
  const chosen = list?.find(({ id }) => id === page);
  return (
    <aside class="look-preview" aria-label={t('look.LookPreview.preview')}>
      <div class="look-preview-bar">
        <Select aria-label={t('look.LookPreview.page_to_show')} value={page ?? ''} disabled={!list} onChange={(e) => choose(e.currentTarget.value)}>
          {!list && <option value="">{t('look.LookPreview.loading_pages')}</option>}
          {list?.map((one) => <option key={one.id} value={one.id}>{pageName(one, list, (p) => p.name)}</option>)}
        </Select>
        <div class="view-toggle">
          <button type="button" aria-pressed={!phone} onClick={() => setPhone(false)}>{t('look.LookPreview.computer')}</button>
          <button type="button" aria-pressed={phone} onClick={() => setPhone(true)}>{t('look.LookPreview.phone')}</button>
        </div>
        {names && <div class="view-toggle">
          <button type="button" aria-pressed={!dark} onClick={() => setDark(false)}>{t('look.LookPreview.light')}</button>
          <button type="button" aria-pressed={dark} onClick={() => setDark(true)}>{t('look.LookPreview.dark')}</button>
        </div>}
      </div>
      {failed ? <LoadError retry={failed.reload}>{t('look.LookPreview.could_not_load_this_page')}</LoadError>
        : tree.value && page && (canvas || !tries) ? (
          <div class={phone ? 'look-page is-phone' : 'look-page'}>
            <PagePreview key={page} pageId={page} root={tree.value.root} closed={!!tree.value.standing?.unreadBy} around={tries ? canvas : undefined} night={dark ? names : undefined} title={t('look.LookPreview.preview_of', { name: chosen?.name ?? '' })} />
          </div>
        ) : <Skeleton label={t('look.LookPreview.loading_the_preview')} lines={8} />}
      <small>{offline ? t('look.LookPreview.visitors_see_it_once_your') : changed ? t('look.LookPreview.this_is_how_it_looks') : t('look.LookPreview.visitors_see_this_look_now')}</small>
    </aside>
  );
}
