import { useEffect, useState } from 'preact/hooks';
import { Skeleton } from '../ui/kit';
import { follow, useSearch } from '../ui/route';
import { readable } from '../ui/time';
import { activityLine, editorHref as href } from './activity';
import { tabUrl } from './settingsTabs';
import { t } from '../words';

type Change = { id: number; actor: string | null; kind: string; page: string; title: string; at: number; action: string; open: boolean };

async function read<T>(path: string, signal: AbortSignal): Promise<T> {
  const res = await fetch('/api/editor/' + path, { signal });
  if (!res.ok) throw new Error();
  return res.json();
}


/** What happened on the site. `?page` would open the editor, so `about` names the page here. */
export const historyUrl = (page: string) => tabUrl('Activity') + '&about=' + encodeURIComponent(page);

export function Timeline() {
  const page = new URLSearchParams(useSearch()).get('about') ?? '';
  return <Rows key={page} page={page} />;
}

function Rows({ page }: { page: string }) {
  const [rows, setRows] = useState<Change[]>([]);
  const [before, setBefore] = useState('');
  const [next, setNext] = useState<number | null>(null);
  const [busy, setBusy] = useState(true);
  const [failed, fail] = useState(false);
  useEffect(() => {
    const controller = new AbortController();
    const params = new URLSearchParams();
    if (page) params.set('page', page);
    if (before) params.set('before', before);
    setBusy(true);
    void read<{events: Change[]; next: number | null}>('dashboard/activity?' + params, controller.signal).then(data => {
      if (controller.signal.aborted) return;
      setRows(old => old.concat(data.events));
      setNext(data.next);
      setBusy(false);
    }).catch(() => { if (!controller.signal.aborted) fail(true); });
    return () => controller.abort();
  }, [before, page]);
  return <section class="timeline">
    {page && <a class="g-button g-button--ghost" href={tabUrl('Activity')} onClick={follow}>{t('pages.Library.all_activity')}</a>}
    <h1 class="screen-title">{page && rows[0] ? `${t('pages.Library.history')}: ${rows[0].title}` : t('pages.Library.activity')}</h1>
    {rows.map(row => {
      const { who, what } = activityLine(row.action, row.actor, row.kind);
      return <div key={row.id} class="event-row">
        <span class="initial" aria-hidden="true">{Array.from(row.actor || 'G')[0]}</span>
        <span><strong>{who}</strong> {what} {row.open ? <a href={href(row.page, row.kind)} onClick={row.kind === 'item' ? follow : undefined}>{row.title}</a> : row.title}</span>
        <time>{readable(row.at)}</time>
      </div>;
    })}
    {!rows.length && !busy && <p>{t('pages.Library.no_page_activity_yet')}</p>}
    {failed ? <p role="alert">{t('pages.Library.couldnt_load_history')} <a href="">{t('pages.Library.reload')}</a></p> : busy ? <Skeleton label={t('pages.Library.loading_history')} /> :
      next !== null && <button class="quiet" onClick={() => setBefore(String(next))}>{t('pages.Library.older_activity')}</button>}
  </section>;
}
