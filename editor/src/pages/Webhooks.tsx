import { messageOf } from '../api/message';
import { useEffect, useState } from 'preact/hooks';
import { Button, Dialog, Input, Select, Table } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { differs, mayLeave, SHOWN_ONCE, useUnsaved } from '../ui/unsaved';
import {
  createWebhook,
  deleteWebhook,
  deliveryLabel,
  EVENT_GROUPS,
  eventLabel,
  FORMATS,
  formatLabel,
  usualFormat,
  getDelivery,
  listDeliveries,
  listWebhooks,
  patchWebhook,
  redeliver,
  testWebhook,
  type Delivery,
  type DeliveryDetail,
  type Format,
  type Webhook,
} from './webhooksApi';
import { readable } from '../ui/time';
import { Icon, MORE } from '../collections/Icon';
import { Menu } from '../ui/Menu';
import { LoadError, Problem } from '../ui/loaded';
import { Empty, Skeleton } from '../ui/kit';
import { Screen } from '../ui/Screen';
import { can } from '../state/role';
import { t } from '../words';


async function copyText(value: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(value);
    return true;
  } catch {
    return false;
  }
}

type Edited = { id?: string; url: string; events: string[]; format: Format };
const blank: Edited = { url: '', events: ['page.published'], format: 'gesso' };

/** Address, format and events of a new or an existing webhook. */
function WebhookForm({ initial, save, close }: {
  initial: Edited; save: (value: Edited) => Promise<void>; close: () => void;
}) {
  const [value, setValue] = useState(initial);
  // The address says what its receiver can read, until somebody says otherwise.
  const [chosen, choose] = useState(initial.format !== usualFormat(initial.url));
  const [busy, setBusy] = useState(false);
  const errors = useFieldErrors();
  const { mayClose } = useUnsaved(differs(value, initial));
  const { events } = value;
  const change = (next: Edited) => {
    errors.clear();
    setValue(next);
  };
  async function submit(event: Event) {
    event.preventDefault();
    setBusy(true);
    try {
      await save(value);
    } catch (cause) {
      errors.fail(cause);
      setBusy(false);
    }
  }
  const toggle = (ids: string[], on: boolean) => change({
    ...value,
    events: on ? [...new Set([...events, ...ids])] : events.filter((id) => !ids.includes(id)),
  });
  return <form class="settings-card" onSubmit={submit}>
    <h2>{value.id ? t('pages.Webhooks.edit_webhook') : t('pages.Webhooks.new_webhook')}</h2>
    <label>{t('pages.Webhooks.endpoint_url')}
      <Input required type="url" value={value.url} placeholder="https://" onInput={(e) => {
        const url = e.currentTarget.value;
        change({ ...value, url, format: chosen ? value.format : usualFormat(url) });
      }}
        {...errors.at('url')} />
      {errors.note('url')}
    </label>
    <label>{t('pages.Webhooks.what_it_sends')}
      <Select value={value.format} onChange={(e) => {
        choose(true);
        change({ ...value, format: e.currentTarget.value as Format });
      }} {...errors.at('format')}>
        {FORMATS.map(([id, label]) => <option key={id} value={id}>{label}</option>)}
      </Select>
      {errors.note('format')}
      {value.id && value.format !== initial.format && <small>{t('pages.Webhooks.from_the_next_event_on')}</small>}
    </label>
    {EVENT_GROUPS.map((group) => {
      const ids = group.events.map(([id]) => id);
      const chosen = ids.filter((id) => events.includes(id)).length;
      return <fieldset class="settings-events" key={group.title}>
        <legend>{group.title}</legend>
        {ids.length > 1 && <label>
          <input type="checkbox" checked={chosen === ids.length} ref={(box) => { if (box) box.indeterminate = chosen > 0 && chosen < ids.length; }}
            onChange={(e) => toggle(ids, e.currentTarget.checked)} />
          {t('pages.Webhooks.all_of_these')}
        </label>}
        {group.events.map(([id, label]) => <label key={id}>
          <input type="checkbox" checked={events.includes(id)} onChange={(e) => toggle([id], e.currentTarget.checked)} />
          {label}
        </label>)}
      </fieldset>;
    })}
    <div class="settings-actions">
      <Button onClick={() => { if (mayClose()) close(); }}>{t('pages.Webhooks.cancel')}</Button>
      <Button variant="primary" type="submit" disabled={busy || !value.url.trim() || events.length === 0}>
        {value.id ? t('pages.Webhooks.save_webhook') : t('pages.Webhooks.create_webhook')}
      </Button>
      {errors.rest()}
    </div>
  </form>;
}

export function Webhooks() {
  const [hooks, setHooks] = useState<Webhook[]>();
  const [edited, edit] = useState<Edited>();
  const [detail, setDetail] = useState<DeliveryDetail>();
  const [secret, setSecret] = useState<{ id: string; value: string }>();
  useUnsaved(!!secret, SHOWN_ONCE);
  const [open, setOpen] = useState('');
  const [logs, setLogs] = useState<Delivery[]>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [notice, setNotice] = useState('');
  const [pending, setPending] = useState<{ title: string; message: string; action: () => void }>();

  async function refresh() {
    setHooks(await listWebhooks());
  }

  async function run(action: () => Promise<void>) {
    setBusy(true);
    setError('');
    setNotice('');
    try {
      await action();
    } catch (cause) {
      setError(messageOf(cause));
    } finally {
      setBusy(false);
    }
  }

  useEffect(() => { void run(refresh); }, []);

  // Watch a delivery that is on its way until its outcome is known.
  const moving = logs?.some((row) => row.status === 'pending' && (row.nextAttemptAt ?? 0) < Date.now() + 15_000);
  useEffect(() => {
    if (!open || !moving) return;
    const timer = setTimeout(() => {
      listDeliveries(open).then(setLogs, (cause) => setError(messageOf(cause)));
    }, 3000);
    return () => clearTimeout(timer);
  }, [open, logs, moving]);

  async function save(value: Edited) {
    const body = { url: value.url.trim(), events: value.events, format: value.format };
    setNotice('');
    if (value.id) {
      const next = await patchWebhook(value.id, body);
      setHooks((current) => current?.map((item) => item.id === next.id ? { ...next, secret: undefined } : item));
      setNotice(t('pages.Webhooks.webhook_saved'));
    } else {
      const hook = await createWebhook(body);
      setHooks((current) => [...(current ?? []), { ...hook, secret: undefined }]);
      if (hook.secret) setSecret({ id: hook.id, value: hook.secret });
      setNotice(t('pages.Webhooks.webhook_created'));
    }
    edit(undefined);
  }
  const form = edited && <WebhookForm key={edited.id ?? 'new'} initial={edited} save={save} close={() => edit(undefined)} />;
  const startEdit = (next: Edited) => {
    // The form for another webhook replaces this one.
    if (edited && !mayLeave()) return;
    edit(next);
    setNotice('');
  };

  async function showLogs(id: string) {
    if (open === id) {
      setOpen('');
      setLogs(undefined);
      return;
    }
    setOpen(id);
    setLogs(undefined);
    setLogs(await listDeliveries(id));
  }

  const add = (variant: 'primary' | 'secondary') => <Button variant={variant} disabled={busy || !hooks} onClick={() => startEdit(blank)}>{t('pages.Webhooks.new_webhook')}</Button>;
  return <Screen class="settings-screen" about={t('pages.Webhooks.send_a_signed_https_request_2')} actions={!edited && !!hooks?.length && add('primary')}>
    {pending && <Dialog title={pending.title} onDismiss={() => setPending(undefined)}>
      <p>{pending.message}</p>
      <div class="confirm-actions">
        <Button onClick={() => setPending(undefined)}>{t('pages.Webhooks.cancel')}</Button>
        <Button variant="danger" onClick={() => { setPending(undefined); pending.action(); }}>{pending.title}</Button>
      </div>
    </Dialog>}
    {detail && <Dialog title={eventLabel(detail.event)} onDismiss={() => setDetail(undefined)}>
      <p>{deliveryLabel(detail)} · {t('pages.Webhooks.tried', { count: detail.attempts })}{detail.responseCode !== null && t('pages.Webhooks.http') + detail.responseCode}{detail.error && ' · ' + detail.error}</p>
      <p>{t('pages.Webhooks.delivery')} <code>{detail.id}</code></p>
      {detail.payload === null ? <p>{detail.event === 'form.submitted' && !can('messages') ? t('pages.Forms.answers_are_for_owners') : t('pages.Webhooks.the_body_of_this_delivery')}</p>
        : <pre class="settings-payload" tabIndex={0}>{JSON.stringify(detail.payload, null, 2)}</pre>}
    </Dialog>}
    {error && (hooks ? <Problem>{error}</Problem> : <LoadError retry={() => void run(refresh)}>{t('pages.Webhooks.failed')}</LoadError>)}
    {notice && <p role="status">{notice}</p>}
    {secret && <aside class="settings-secret">
      <h2>{t('pages.Webhooks.signing_secret')}</h2>
      <p>{t('pages.Webhooks.copy_this_now_gesso_will')}</p>
      <Input readOnly aria-label={t('pages.Webhooks.signing_secret')} value={secret.value} onFocus={(e) => e.currentTarget.select()} />
      <div class="settings-actions">
        <Button variant="primary" onClick={() => void copyText(secret.value).then((ok) => setNotice(ok ? t('pages.Webhooks.secret_copied') : t('pages.Webhooks.select_the_secret_and_copy')))}>{t('pages.Webhooks.copy_secret')}</Button>
        <Button onClick={() => setSecret(undefined)}>{t('pages.Webhooks.ive_saved_it')}</Button>
      </div>
    </aside>}
    {edited && !edited.id && form}
    {!hooks && busy && <Skeleton rows label={t('pages.Webhooks.loading_webhooks')} />}
    {hooks?.length === 0 && !edited && <Empty title={t('pages.Webhooks.no_webhooks_yet')} action={add('primary')} />}
    {hooks && hooks.length > 0 && <ul class="settings-list">
      {hooks.map((hook) => <li class="settings-card" key={hook.id}>
        <div class="settings-row">
          <div>
            <h2>{hook.url}</h2>
            <p>{hook.enabled ? t('pages.Webhooks.active') : t('pages.Webhooks.paused')}{hook.format !== 'gesso' && ' · ' + formatLabel(hook.format)} · {hook.events.map(eventLabel).join(', ')}</p>
          </div>
          <div class="settings-actions">
            <Button disabled={busy} onClick={() => void run(() => showLogs(hook.id))}>
              {open === hook.id ? t('pages.Webhooks.hide_deliveries') : t('pages.Webhooks.deliveries')}
            </Button>
            <Button disabled={busy} onClick={() => startEdit({ id: hook.id, url: hook.url, events: hook.events, format: hook.format })}>{t('pages.Webhooks.edit')}</Button>
            <Menu variant="ghost" class="g-close" aria-label={t('collections.ItemList.more_for', { name: hook.url })} label={<Icon path={MORE} size={18} />}>
            <button type="button" disabled={busy} onClick={() => void run(async () => {
              const next = await patchWebhook(hook.id, { enabled: !hook.enabled });
              setHooks((current) => current?.map((item) => item.id === hook.id ? { ...next, secret: undefined } : item));
              setNotice(next.enabled ? t('pages.Webhooks.webhook_resumed') : t('pages.Webhooks.webhook_paused'));
            })}>{hook.enabled ? t('pages.Webhooks.pause') : t('pages.Webhooks.resume')}</button>
            <button type="button" disabled={busy} onClick={() => void run(async () => {
              const result = await testWebhook(hook.id);
              if (open === hook.id) setLogs(await listDeliveries(hook.id));
              setNotice(result.status === 'success' ? t('pages.Webhooks.test_delivery_succeeded') : t('pages.Webhooks.test_delivery_failed'));
            })}>{t('pages.Webhooks.test_delivery')}</button>
            <button type="button" disabled={busy} onClick={() => setPending({
              title: t('pages.Webhooks.replace_secret'),
              message: t('pages.Webhooks.requests_are_signed_with_the'),
              action: () => void run(async () => {
                const next = await patchWebhook(hook.id, { rotateSecret: true });
                if (next.secret) setSecret({ id: hook.id, value: next.secret });
              }),
            })}>{t('pages.Webhooks.replace_secret')}</button>
            <hr />
            <button type="button" class="danger" disabled={busy} onClick={() => setPending({
              title: t('pages.Webhooks.delete_webhook'),
              message: t('pages.Webhooks.stop_sending_events_to_this'),
              action: () => void run(async () => {
                await deleteWebhook(hook.id);
                setHooks((current) => current?.filter((item) => item.id !== hook.id));
                if (open === hook.id) { setOpen(''); setLogs(undefined); }
                setNotice(t('pages.Webhooks.webhook_deleted'));
              }),
            })}>{t('pages.Webhooks.delete')}</button>
            </Menu>
          </div>
        </div>
        {edited?.id === hook.id && form}
        {open === hook.id && <div class="settings-deliveries">
          {!logs && busy && <Skeleton label={t('pages.Webhooks.loading_deliveries')} />}
          {logs && logs.length === 0 && <p>{t('pages.Webhooks.no_deliveries_yet')}</p>}
          {logs && logs.length > 0 && <Table caption={t('pages.Webhooks.recent_deliveries')}>
            <thead><tr><th scope="col">{t('pages.Webhooks.event')}</th><th scope="col">{t('pages.Webhooks.status')}</th><th scope="col">{t('pages.Webhooks.code')}</th><th scope="col">{t('pages.Webhooks.attempts_2')}</th><th scope="col">{t('pages.Webhooks.when')}</th><th scope="col">{t('pages.Webhooks.actions')}</th></tr></thead>
            <tbody>{logs.map((row) => <tr key={row.id}>
              <td>{eventLabel(row.event)}{row.redeliveryOf && t('pages.Webhooks.sent_again')}</td>
              <td>{deliveryLabel(row)}{row.error ? ' · ' + row.error : ''}
                {row.status === 'pending' && row.attempts > 0 && row.nextAttemptAt !== null && <small> {t('pages.Webhooks.next_attempt', { nextAttemptAt: readable(row.nextAttemptAt) })}</small>}</td>
              <td>{row.responseCode ?? '—'}</td>
              <td>{row.attempts}</td>
              <td><time dateTime={new Date(row.createdAt).toISOString()}>{readable(row.createdAt)}</time></td>
              <td><div class="settings-actions">
                <Button disabled={busy} onClick={() => void run(async () => setDetail(await getDelivery(hook.id, row.id)))}>{t('pages.Webhooks.view')}</Button>
                {row.canRedeliver && <Button disabled={busy} onClick={() => void run(async () => {
                  const again = await redeliver(hook.id, row.id);
                  setLogs((current) => [again, ...(current ?? [])]);
                  setNotice(t('pages.Webhooks.queued_again'));
                })}>{t('pages.Webhooks.send_again')}</Button>}
              </div></td>
            </tr>)}</tbody>
          </Table>}
        </div>}
      </li>)}
    </ul>}
  </Screen>;
}
