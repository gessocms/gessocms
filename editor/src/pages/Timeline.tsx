import { useEffect, useState } from 'preact/hooks';
import { Button } from '../ui/controls';
import { Empty, Skeleton } from '../ui/kit';
import { LoadError } from '../ui/loaded';
import { Screen } from '../ui/Screen';
import { follow, useSearch } from '../ui/route';
import { readable } from '../ui/time';
import { activityLine, editorHref as href } from './activity';
import { tabUrl } from './settingsTabs';
import { t } from '../words';

type Change = { id: number; actor: string | null; kind: string; page: string; title: string; at: number; action: string; open: boolean; app?: string | null; suggestion?: string | null };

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
  const [attempt, again] = useState(0);
  useEffect(() => {
    const controller = new AbortController();
    const params = new URLSearchParams();
    if (page) params.set('page', page);
    if (before) params.set('before', before);
    setBusy(true);
    fail(false);
    void read<{events: Change[]; next: number | null}>('dashboard/activity?' + params, controller.signal).then(data => {
      if (controller.signal.aborted) return;
      setRows(old => old.concat(data.events));
      setNext(data.next);
      setBusy(false);
    }).catch(() => { if (!controller.signal.aborted) fail(true); });
    return () => controller.abort();
  }, [before, page, attempt]);
  return <Screen class="timeline" title={page ? t('pages.Library.history') + (rows[0] ? `: ${rows[0].title}` : '') : undefined}
    back={page ? { label: t('pages.Library.all_activity'), href: tabUrl('Activity'), onClick: follow } : undefined}>
    {rows.map(row => {
      const { who, what } = activityLine(row.action, row.actor, row.kind, row.app);
      const change = row.suggestion && '?change=' + encodeURIComponent(row.suggestion);
      // One that changes no text of a page goes by its own title.
      const own = row.kind === 'suggestion';
      return <div key={row.id} class="event-row">
        <span class="initial" aria-hidden="true">{Array.from(row.actor || 'G')[0]}</span>
        <span><strong>{who}</strong> {what} {own ? <a href={change || undefined}>{row.title || t('suggest.title')}</a>
          : row.open ? <a href={href(row.page, row.kind)} onClick={row.kind === 'item' ? follow : undefined}>{row.title}</a> : row.title}
          {!own && change && <> · <a href={change}>{t('versions.history.suggestion')}</a></>}</span>
        <time>{readable(row.at)}</time>
      </div>;
    })}
    {!rows.length && !busy && <Empty title={t('pages.Library.no_page_activity_yet')} />}
    {failed ? <LoadError retry={() => again((n) => n + 1)}>{t('pages.Library.couldnt_load_history')}</LoadError> : busy ? <Skeleton rows label={t('pages.Library.loading_history')} /> :
      next !== null && <Button onClick={() => setBefore(String(next))}>{t('pages.Library.older_activity')}</Button>}
  </Screen>;
}
