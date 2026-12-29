import { useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { can } from '../state/role';
import { LoadError, Problem, useLoaded } from '../ui/loaded';
import { readSite, saveSite } from './liveApi';
import { t } from '../words';

/** One file with all texts, for a program or a search box of somebody's own. */
export function SearchFile({ siteId }: { siteId: string }) {
  const { value: site, error, reload, set } = useLoaded(() => readSite(siteId), [siteId]);
  const [busy, wait] = useState(false);
  const [notice, note] = useState('');
  const [failed, fail] = useState('');
  async function save(search: boolean) {
    wait(true);
    note('');
    fail('');
    try {
      const next = await saveSite(siteId, { search });
      if (!next) return;
      set(next);
      note(search ? t('pages.SearchFile.is_on') : t('pages.SearchFile.is_off'));
    } catch (cause) {
      fail(messageOf(cause));
    } finally {
      wait(false);
    }
  }
  return <article>
    <h2>{t('pages.SearchFile.title')}</h2>
    <p id="search-file-help">{t('pages.SearchFile.help', { code: <code>/search.json</code> })}</p>
    {error && <LoadError retry={reload}>{t('pages.Host.this_part_couldnt_be_loaded')}</LoadError>}
    {site && <label class="check"><input type="checkbox" checked={site.search} disabled={busy || !can('manageSettings')} aria-describedby="search-file-help"
      onChange={(e) => void save(e.currentTarget.checked)} /> {t('pages.SearchFile.publish')}</label>}
    <p role="status">{notice}</p>
    {failed && <Problem>{failed}</Problem>}
  </article>;
}
