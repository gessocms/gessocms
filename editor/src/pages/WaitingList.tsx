import { useState } from 'preact/hooks';
import { request } from '../api/request';
import { Icon } from '../collections/Icon';
import { sinceText } from '../collections/model';
import { Button } from '../ui/controls';
import { Skeleton } from '../ui/kit';
import { LoadError, Problem, useLoaded } from '../ui/loaded';
import { follow } from '../ui/route';
import { plainDay } from '../ui/time';
import { headers } from '../api/csrf';
import { isSaid, isTask, isTold, nextStep, placeOf, whatHappened, type Desk, type Seen, type Waiting } from './desk';
import { tabUrl } from './settingsTabs';
import { t } from '../words';

const SPARK = 'M12 3q0 9 9 9-9 0-9 9 0-9-9-9 9 0 9-9z';
/** Comments that are shown at first, and with each step after. */
const SOME = 50;

/** What came after the list was loaded stays new. Sent even when the screen is left for the page it is about. */
async function markRead({ at, guests }: Seen, id?: string): Promise<void> {
  const path = id ? `${encodeURIComponent(id)}/read` : 'read-all';
  const res = await fetch(`/api/editor/notifications/${path}?at=${encodeURIComponent(at)}&guests=${guests}`, {
    method: 'POST', headers: headers(document.cookie), keepalive: true,
  });
  if (!res.ok) throw new Error();
}

/** A name must not turn the words around it, whatever script it is in. */
export function Happened(event: Parameters<typeof whatHappened>[0]) {
  const [before, who, after] = whatHappened(event);
  return <>{before}{who && <bdi>{who}</bdi>}{after}</>;
}

const Mark = ({ name }: { name: string | null }) => <span class="row-mark" aria-hidden="true">{Array.from(name || 'g')[0].toUpperCase()}</span>;

/** What waits for this person, and below it what is only told. Home and the bell show the same rows. */
export function WaitingList({ desk, changed, titled }: { desk: Desk; changed: () => void; /** What stands above it says already that things are told. */ titled?: boolean }) {
  const { waiting, more, seen, messages: { unread } } = desk;
  const [failed, fail] = useState(false);
  const read = (id?: string) => {
    fail(false);
    void markRead(seen, id).then(changed, () => fail(true));
  };
  const row = (row: Waiting) => {
    const task = isTask(row.kind);
    const open = (event: MouseEvent) => {
      if (!task) read(row.id);
      if (!row.pageId) follow(event);
    };
    return (
      <li key={row.kind + row.id}>
        {row.kind === 'unread' || row.kind === 'suggestion' ? <span class="row-mark row-mark--ai" aria-hidden="true"><Icon path={SPARK} /></span> : <Mark name={row.by} />}
        <div>
          <a href={placeOf(row)} onClick={open}>{row.title}</a>
          <p><Happened {...row} /> · <time dateTime={new Date(row.at).toISOString()}>{sinceText(row.at)}</time>{row.language && ` · ${row.language}`}{row.dueOn && <> · <b>{t('pages.waiting.by_day', { day: plainDay(row.dueOn) })}</b></>}</p>
          {row.note && <p class="row-note">{isSaid(row.kind) ? t('pages.waiting.note', { note: row.note }) : row.note}</p>}
        </div>
        <span class="row-does">
          {!task && <Button variant="ghost" onClick={() => read(row.id)} aria-label={`${t('pages.waiting.read')}: ${row.title}`}>{t('pages.waiting.read')}</Button>}
          <a class="g-button g-button--secondary" href={placeOf(row)} onClick={open} aria-label={`${nextStep(row.kind)}: ${row.title}`}>{nextStep(row.kind)}</a>
        </span>
      </li>
    );
  };
  const told = waiting.filter(isTold);
  const asks = waiting.filter((one) => !isTold(one));
  return (
    <>
      {(unread > 0 || asks.length > 0) && <ul class="rows rows--waiting">
        {unread > 0 && (
          <li key="messages">
            <span class="row-mark" aria-hidden="true"><Icon path="M4 4h16v12h-9l-5 4v-4H4z" /></span>
            <div>
              <a href={tabUrl('Forms')} onClick={follow}>{t('pages.waiting.messages', { count: unread, number: unread > 99 ? '99+' : unread })}</a>
              <p>{t('pages.waiting.messages_hint')}</p>
            </div>
            <a class="g-button g-button--secondary" href={tabUrl('Forms')} onClick={follow}>{t('pages.waiting.read_them', { count: unread })}</a>
          </li>
        )}
        {asks.map(row)}
      </ul>}
      {told.length > 0 && <>
        {!titled && <h3 class="rows-told">{t('pages.waiting.told')}</h3>}
        <ul class="rows rows--waiting">{told.map(row)}</ul>
      </>}
      {failed && <Problem>{t('pages.waiting.not_read')}</Problem>}
      {waiting.filter((row) => !isTask(row.kind)).length + more > 1 && (
        <div class="rows-foot">
          {more > 0 && <p>{t('pages.waiting.more', { count: more })}</p>}
          <Button variant="ghost" onClick={() => read()}>{t('pages.waiting.all_read')}</Button>
        </div>
      )}
    </>
  );
}

interface Comment {
  id: string;
  pageId: string | null;
  itemId: string | null;
  pageTitle: string;
  body: string;
  authorName: string | null;
  guest: boolean;
  createdAt: string;
  language?: string;
}

function Comments({ siteId }: { siteId: string }) {
  const { value, error, reload } = useLoaded((signal) => request<{ comments: Comment[] }>(`/sites/${encodeURIComponent(siteId)}/inbox`, { signal }), [siteId]);
  const [most, show] = useState(SOME);
  if (error) return <LoadError retry={reload}>{t('pages.waiting.comments_failed')}</LoadError>;
  if (!value) return <Skeleton label={t('pages.waiting.loading')} />;
  const all = value.comments;
  if (!all.length) return <p>{t('pages.waiting.no_comments')}</p>;
  return (
    <>
      <ul class="rows">
        {all.slice(0, most).map(({ id, pageId, itemId, pageTitle, body, authorName, guest, createdAt, language }) => (
          <li key={id}>
            <Mark name={authorName} />
            <div>
              <a href={placeOf({ kind: 'comment', pageId, itemId, threadId: id, reviewId: null })} onClick={(event) => { if (!pageId) follow(event); }}>{pageTitle}</a>
              <p><bdi>{authorName || t('pages.Threads.former_member')}</bdi>{guest && t('pages.Threads.guest')} · <time dateTime={createdAt}>{sinceText(Date.parse(createdAt))}</time>{language && ` · ${language}`}</p>
              <p class="row-note">{body}</p>
            </div>
          </li>
        ))}
      </ul>
      {all.length > most && <Button variant="ghost" onClick={() => show(most + SOME)}>{t('pages.waiting.more_comments')}</Button>}
    </>
  );
}

/** Every conversation of the site that nobody has settled, whether it is news to this person or not. */
export function OpenComments({ siteId, count }: { siteId: string; count: number }) {
  const [open, show] = useState(false);
  if (!count) return null;
  return (
    <div class="open-comments">
      <Button variant="ghost" aria-expanded={open} onClick={() => show(!open)}>{t('pages.waiting.comments', { count })}</Button>
      {open && <Comments siteId={siteId} />}
    </div>
  );
}
