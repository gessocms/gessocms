import { Icon } from '../collections/Icon';
import { sinceText } from '../collections/model';
import { Button } from '../ui/controls';
import { follow } from '../ui/route';
import { headers } from './api';
import { isTask, nextStep, placeOf, whatHappened, type Waiting } from './desk';
import { tabUrl } from './settingsTabs';
import { t } from '../words';

const SPARK = 'M12 3q0 9 9 9-9 0-9 9 0-9-9-9 9 0 9-9z';

/** Sent even when the screen is left for the page it is about. */
const markRead = (id: string) =>
  fetch(`/api/editor/notifications/${encodeURIComponent(id)}/read`, { method: 'POST', headers: headers(document.cookie), keepalive: true });

/** What waits for this person. Home and the bell show the same rows. */
export function WaitingList({ rows, unread = 0, changed }: {
  rows: Waiting[];
  /** Messages of visitors that this person has not read. */
  unread?: number;
  changed: () => void;
}) {
  const read = (id: string) => void markRead(id).then(changed, () => {});
  return (
    <ul class="rows rows--waiting">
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
      {rows.map((row) => {
        const task = isTask(row.kind);
        const open = (event: MouseEvent) => {
          if (!task) read(row.id);
          if (!row.pageId) follow(event);
        };
        return (
          <li key={row.kind + row.id}>
            <span class={row.kind === 'unread' ? 'row-mark row-mark--ai' : 'row-mark'} aria-hidden="true">
              {row.kind === 'unread' ? <Icon path={SPARK} /> : Array.from(row.by || 'g')[0].toUpperCase()}
            </span>
            <div>
              <a href={placeOf(row)} onClick={open}>{row.title}</a>
              <p>{whatHappened(row)} · <time dateTime={new Date(row.at).toISOString()}>{sinceText(row.at)}</time></p>
              {row.note && <p class="row-note">{t('pages.waiting.note', { note: row.note })}</p>}
            </div>
            {task ? (
              <a class="g-button g-button--secondary" href={placeOf(row)} onClick={open} aria-label={`${nextStep(row.kind)}: ${row.title}`}>{nextStep(row.kind)}</a>
            ) : (
              <Button variant="ghost" onClick={() => read(row.id)} aria-label={`${t('pages.waiting.read')}: ${row.title}`}>{t('pages.waiting.read')}</Button>
            )}
          </li>
        );
      })}
    </ul>
  );
}
