import { useLayoutEffect, useRef, useState } from 'preact/hooks';
import { request } from '../api/request';
import { sinceText } from '../collections/model';
import { Button, Close } from '../ui/controls';
import { Skeleton } from '../ui/kit';
import { LoadError, useLoaded } from '../ui/loaded';
import { placeOf, waitsIn, type DeskState } from './desk';
import { DecidedRequests } from './Requests';
import { Happened, OpenComments, WaitingList } from './WaitingList';
import { follow, go } from '../ui/route';
import { t } from '../words';

interface Notice {
  id: string;
  kind: string;
  pageId: string | null;
  itemId: string | null;
  threadId: string | null;
  reviewId: string | null;
  releaseId?: string | null;
  pageTitle: string;
  detail: string;
  actorName: string | null;
  guest: boolean;
  createdAt: string;
  readAt: string | null;
}

/** What was read already, the latest of it. */
function Earlier({ close }: { close: () => void }) {
  const { value, error, reload } = useLoaded((signal) => request<{ notifications: Notice[] }>('/notifications', { signal }), []);
  if (error) return <LoadError retry={reload}>{t('pages.waiting.earlier_failed')}</LoadError>;
  if (!value) return <Skeleton label={t('pages.waiting.loading')} />;
  const rows = value.notifications.filter((notice) => notice.readAt);
  if (!rows.length) return <p>{t('pages.waiting.no_earlier')}</p>;
  return (
    <ul class="rows">
      {rows.map((notice) => (
        <li key={notice.id}>
          <div>
            <a href={placeOf(notice)} onClick={(event) => { if (!notice.pageId) follow(event); close(); }}>{notice.pageTitle}</a>
            <p><Happened kind={notice.kind} by={notice.actorName} guest={notice.guest} /> · <time dateTime={notice.createdAt}>{sinceText(Date.parse(notice.createdAt))}</time></p>
            {!notice.pageId && !notice.itemId && !notice.reviewId && !notice.releaseId && notice.detail && <p class="row-note">{notice.detail}</p>}
          </div>
        </li>
      ))}
    </ul>
  );
}

/** The bell: the list of Home from every screen, and what came before. */
export function BellPanel({ siteId, desk, failed, reload, close }: DeskState & { siteId: string; close: () => void }) {
  const [past, look] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const bell = document.querySelector('.bell')?.getBoundingClientRect();
    if (bell) {
      box.current!.style.setProperty('--below', bell.bottom + 8 + 'px');
      box.current!.style.setProperty('--beside', document.documentElement.clientWidth - bell.right + 'px');
    }
    box.current!.showPopover();
    box.current!.focus({ preventScroll: true });
  }, []);
  return (
    <div ref={box} popover="auto" class="bell-panel" role="dialog" aria-labelledby="bell-title" tabIndex={-1}
      onToggle={(event) => (event as unknown as ToggleEvent).newState === 'closed' && close()}>
      <header><h2 id="bell-title">{t('pages.waiting.title')}</h2><Close label={t('ui.controls.close_dialog')} onClick={() => box.current?.hidePopover()} /></header>
      {failed && <LoadError retry={reload}>{t('pages.waiting.failed')}</LoadError>}
      {!desk ? !failed && <Skeleton label={t('pages.waiting.loading')} />
        : (
          <div onClick={(event) => { if ((event.target as Element).closest('a')) close(); }}>
            {waitsIn(desk) ? <WaitingList desk={desk} changed={reload} /> : <p>{t('pages.waiting.none')}</p>}
            <OpenComments siteId={siteId} count={desk.comments} />
          </div>
        )}
      {past ? <>
        <h3>{t('pages.waiting.earlier')}</h3>
        <Earlier close={close} />
        <h3>{t('pages.waiting.decided')}</h3>
        <DecidedRequests siteId={siteId} open={(id) => { if (go('?request=' + encodeURIComponent(id))) close(); }} />
      </> : <Button variant="ghost" onClick={() => look(true)}>{t('pages.waiting.show_earlier')}</Button>}
    </div>
  );
}
