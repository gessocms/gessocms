import { useEffect, useId, useState } from 'preact/hooks';
import { messageOf, request } from '../api/request';
import { sinceText } from '../collections/model';
import { Button, Close, Dialog } from '../ui/controls';
import { Empty, Skeleton } from '../ui/kit';
import { LoadError, Problem } from '../ui/loaded';
import { announce } from '../ui/notice';
import { readable } from '../ui/time';
import { deskChanged } from './desk';
import type { SiteForm } from './Forms';
import { deletionBatches, summaryOf } from './formsLogic';
import { t } from '../words';

export interface Message { id: number; form: string; createdAt: number; answers: string[]; read: boolean }
interface Batch { messages: Message[]; nextBefore: number | null }

/** What visitors sent, the newest first. Opening one is reading it. `only` keeps to one form. */
export function MessageList({ siteId, forms, only }: { siteId: string; forms: SiteForm[]; only?: string }) {
  const base = '/sites/' + encodeURIComponent(siteId);
  const id = useId();
  const [rows, setRows] = useState<Message[]>();
  const [next, setNext] = useState<number | null>(null);
  const [open, show] = useState<number>();
  const [chosen, choose] = useState<ReadonlySet<number>>(new Set());
  const [doomed, doom] = useState<number[]>();
  const [busy, wait] = useState(false);
  const [failed, fail] = useState(false);
  const [error, setError] = useState('');

  async function load(before?: number) {
    wait(true);
    fail(false);
    const query = new URLSearchParams({ ...(only && { form: only }), ...(before !== undefined && { before: String(before) }) });
    try {
      const batch = await request<Batch>(`${base}/messages?${query}`);
      setRows((old) => (before === undefined ? batch.messages : [...(old ?? []), ...batch.messages]));
      setNext(batch.nextBefore);
    } catch {
      fail(true);
    }
    wait(false);
  }
  useEffect(() => void load(), []);

  async function run(action: () => Promise<unknown>) {
    wait(true);
    setError('');
    try {
      await action();
      deskChanged();
    } catch (cause) {
      setError(messageOf(cause));
    }
    wait(false);
  }
  /** `ids`, or everything up to the newest one on this list. */
  const read = (ids?: number[]) => run(async () => {
    await request(base + '/messages/read', { method: 'POST', body: ids ? { ids } : { upTo: rows![0].id } });
    setRows((old) => old?.map((row) => (!ids || ids.includes(row.id) ? { ...row, read: true } : row)));
    choose(new Set());
  });
  const remove = (ids: number[]) => run(async () => {
    const of = (form: string) => rows!.filter((row) => row.form === form && ids.includes(row.id)).map((row) => row.id);
    for (const form of forms) {
      for (const body of of(form.id).length ? deletionBatches({ ids: of(form.id) }) : []) {
        await request(`${base}/forms/${encodeURIComponent(form.id)}/submissions/delete`, { method: 'POST', body });
      }
    }
    setRows((old) => old?.filter((row) => !ids.includes(row.id)));
    choose(new Set());
    announce(t('pages.Messages.deleted', { count: ids.length }));
  });

  if (failed && !rows) return <LoadError retry={() => void load()}>{t('pages.Messages.failed')}</LoadError>;
  if (!rows) return <Skeleton rows label={t('pages.Messages.loading')} />;
  if (!rows.length) return <Empty title={t('pages.Messages.none')}>{t('pages.Messages.arrive_here')}</Empty>;
  const several = !only && forms.length > 1;
  const unread = rows.filter((row) => !row.read);
  return (
    <section class="messages" aria-label={t('pages.settingsTabs.forms')}>
      {error && <Problem>{error}</Problem>}
      <div class="messages-tools">
        <label><input type="checkbox" checked={chosen.size === rows.length} ref={(box) => {
          if (box) box.indeterminate = chosen.size > 0 && chosen.size < rows.length;
        }} onChange={() => choose(new Set(chosen.size ? [] : rows.map((row) => row.id)))} /> {t('pages.Messages.choose_all')}</label>
        {!only && unread.length > 0 && <Button variant="ghost" disabled={busy} onClick={() => void read()}>{t('pages.Messages.read_all')}</Button>}
      </div>
      <ul class="message-list">
        {rows.map((row) => {
          const form = forms.find((one) => one.id === row.form);
          const { who, text, mail } = summaryOf(form?.fields ?? [], row.answers);
          const shown = open === row.id;
          return (
            <li key={row.id} class={`message${row.read ? '' : ' is-new'}${chosen.has(row.id) ? ' is-chosen' : ''}`}>
              <div class="message-row">
                <label class="message-pick"><input type="checkbox" aria-label={t('pages.Messages.choose', { who })} checked={chosen.has(row.id)} onChange={(event) => {
                  const after = new Set(chosen);
                  if (event.currentTarget.checked) after.add(row.id);
                  else after.delete(row.id);
                  choose(after);
                }} /></label>
                <button type="button" class="message-open" aria-expanded={shown} aria-controls={shown ? `${id}-${row.id}` : undefined} onClick={() => {
                  show(shown ? undefined : row.id);
                  if (!shown && !row.read) void read([row.id]);
                }}>
                  <strong>{!row.read && <span class="message-new"><span class="sr-only">{t('pages.menu.new')} </span></span>}{who}</strong>
                  <span class="message-text">{text}</span>
                  {several && <span class="message-form">{form?.title}</span>}
                  <time dateTime={new Date(row.createdAt).toISOString()} title={readable(row.createdAt)}>{sinceText(row.createdAt)}</time>
                </button>
              </div>
              {shown && <div class="message-body" id={`${id}-${row.id}`}>
                <dl>{row.answers.map((answer, i) => <div key={i}><dt>{form?.fields[i]?.label}</dt><dd>{answer || '–'}</dd></div>)}</dl>
                <p>{form?.title} · {readable(row.createdAt)}</p>
                <div class="message-actions">
                  {mail && <a class="g-button" href={'mailto:' + encodeURIComponent(mail).replace('%40', '@')}>{t('pages.Messages.answer')}</a>}
                  <Button variant="ghost" disabled={busy} onClick={() => doom([row.id])}>{t('pages.Messages.delete')}</Button>
                </div>
              </div>}
            </li>
          );
        })}
      </ul>
      {failed ? <LoadError retry={() => void load(next ?? undefined)}>{t('pages.Messages.failed')}</LoadError>
        : next !== null && <Button disabled={busy} onClick={() => void load(next)}>{t('pages.Messages.older')}</Button>}
      {chosen.size > 0 && <div class="bulk-bar" role="region" aria-label={t('pages.Messages.chosen')}>
        <strong role="status">{t('pages.Messages.number', { count: chosen.size })}</strong>
        <span>
          <Button disabled={busy} onClick={() => void read([...chosen])}>{t('pages.Messages.read')}</Button>
          <Button disabled={busy} onClick={() => doom([...chosen])}>{t('pages.Messages.delete')}</Button>
          <Close label={t('collections.Bulk.clear')} onClick={() => choose(new Set())} />
        </span>
      </div>}
      {doomed && <Dialog title={t('pages.Messages.sure', { count: doomed.length })} onDismiss={() => doom(undefined)}>
        <p>{t('pages.Messages.for_good')}</p>
        <div class="confirm-actions">
          <Button onClick={() => doom(undefined)}>{t('pages.Messages.keep')}</Button>
          <Button variant="danger" onClick={() => {
            doom(undefined);
            void remove(doomed);
          }}>{t('pages.Messages.delete')}</Button>
        </div>
      </Dialog>}
    </section>
  );
}
