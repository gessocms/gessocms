import { useEffect, useState } from 'preact/hooks';
import { request } from '../api/request';
import { PagePreview } from '../canvas/PagePreview';
import { pageName } from '../pages/pageName';
import type { Node } from '../state/types';
import { Button, Select } from '../ui/controls';
import { Empty, Skeleton } from '../ui/kit';
import { LoadError, useLoaded } from '../ui/loaded';
import { t } from '../words';

type Listed = { id: string; name: string; slug: string };

/** A page of the site in the look that is being made, before visitors get it. */
export function LookPreview({ page, choose, canvas, tries, changed }: {
  siteId: string;
  page: string | undefined;
  choose: (page: string) => void;
  /** What surrounds the page in the draft. Absent until the server has worked it out. */
  canvas: Record<string, unknown> | undefined;
  /** Whether to wait for it. Who may not change the look sees the page as it is. */
  tries: boolean;
  changed: boolean;
}) {
  const [phone, setPhone] = useState(() => innerWidth < 640);
  const pages = useLoaded(async (signal) => (await request<{ pages: Listed[] }>('/dashboard/pages', { signal })).pages, []);
  const tree = useLoaded(async (signal) => (page ? (await request<{ root: Node }>('/pages/' + encodeURIComponent(page), { signal })).root : null), [page]);
  useEffect(() => {
    const list = pages.value;
    if (!page && list?.length) choose((list.find(({ slug }) => !slug || slug === '/') ?? list[0]).id);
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
        <Button aria-pressed={!phone} onClick={() => setPhone(false)}>{t('look.LookPreview.computer')}</Button>
        <Button aria-pressed={phone} onClick={() => setPhone(true)}>{t('look.LookPreview.phone')}</Button>
      </div>
      {failed ? <LoadError retry={failed.reload}>{t('look.LookPreview.could_not_load_this_page') + failed.error}</LoadError>
        : tree.value && page && (canvas || !tries) ? (
          <div class={phone ? 'look-page is-phone' : 'look-page'}>
            <PagePreview key={page} pageId={page} root={tree.value} around={tries ? canvas : undefined} title={t('look.LookPreview.preview_of', { name: chosen?.name ?? '' })} />
          </div>
        ) : <Skeleton label={t('look.LookPreview.loading_the_preview')} lines={8} />}
      <small>{changed ? t('look.LookPreview.this_is_how_it_looks') : t('look.LookPreview.visitors_see_this_look_now')}</small>
    </aside>
  );
}
