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

const when = (ms: number) => new Date(ms).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });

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
    <h2>{value.id ? 'Edit webhook' : 'New webhook'}</h2>
    <label>Endpoint URL
      <Input required type="url" value={value.url} placeholder="https://" onInput={(e) => {
        const url = e.currentTarget.value;
        change({ ...value, url, format: chosen ? value.format : usualFormat(url) });
      }}
        {...errors.at('url')} />
      {errors.note('url')}
    </label>
    <label>What it sends
      <Select value={value.format} onChange={(e) => {
        choose(true);
        change({ ...value, format: e.currentTarget.value as Format });
      }} {...errors.at('format')}>
        {FORMATS.map(([id, label]) => <option key={id} value={id}>{label}</option>)}
      </Select>
      {errors.note('format')}
      {value.id && value.format !== initial.format && <small>From the next event on. What is in the list of deliveries stays as it is, also when you send it again.</small>}
    </label>
    {EVENT_GROUPS.map((group) => {
      const ids = group.events.map(([id]) => id);
      const chosen = ids.filter((id) => events.includes(id)).length;
      return <fieldset class="settings-events" key={group.title}>
        <legend>{group.title}</legend>
        {ids.length > 1 && <label>
          <input type="checkbox" checked={chosen === ids.length} ref={(box) => { if (box) box.indeterminate = chosen > 0 && chosen < ids.length; }}
            onChange={(e) => toggle(ids, e.currentTarget.checked)} />
          All of these
        </label>}
        {group.events.map(([id, label]) => <label key={id}>
          <input type="checkbox" checked={events.includes(id)} onChange={(e) => toggle([id], e.currentTarget.checked)} />
          {label}
        </label>)}
      </fieldset>;
    })}
    <div class="settings-actions">
      <Button onClick={() => { if (mayClose()) close(); }}>Cancel</Button>
      <Button variant="primary" type="submit" disabled={busy || !value.url.trim() || events.length === 0}>
        {value.id ? 'Save webhook' : 'Create webhook'}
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
      setError(cause instanceof Error ? cause.message : 'The request failed.');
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
      listDeliveries(open).then(setLogs, (cause) => setError(cause instanceof Error ? cause.message : 'The request failed.'));
    }, 3000);
    return () => clearTimeout(timer);
  }, [open, logs, moving]);

  async function save(value: Edited) {
    const body = { url: value.url.trim(), events: value.events, format: value.format };
    setNotice('');
    if (value.id) {
      const next = await patchWebhook(value.id, body);
      setHooks((current) => current?.map((item) => item.id === next.id ? { ...next, secret: undefined } : item));
      setNotice('Webhook saved.');
    } else {
      const hook = await createWebhook(body);
      setHooks((current) => [...(current ?? []), { ...hook, secret: undefined }]);
      if (hook.secret) setSecret({ id: hook.id, value: hook.secret });
      setNotice('Webhook created.');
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

  return <section class="settings-panel settings-wide">
    {pending && <Dialog title={pending.title} onDismiss={() => setPending(undefined)}>
      <p>{pending.message}</p>
      <div class="confirm-actions">
        <Button onClick={() => setPending(undefined)}>Cancel</Button>
        <Button variant="danger" onClick={() => { setPending(undefined); pending.action(); }}>{pending.title}</Button>
      </div>
    </Dialog>}
    {detail && <Dialog title={eventLabel(detail.event)} onDismiss={() => setDetail(undefined)}>
      <p>{deliveryLabel(detail)} · {detail.attempts} {detail.attempts === 1 ? 'attempt' : 'attempts'}{detail.responseCode !== null && ' · HTTP ' + detail.responseCode}{detail.error && ' · ' + detail.error}</p>
      <p>Delivery <code>{detail.id}</code></p>
      {detail.payload === null ? <p>The body of this delivery is no longer kept.</p>
        : <pre class="settings-payload" tabIndex={0}>{JSON.stringify(detail.payload, null, 2)}</pre>}
    </Dialog>}
    <header class="settings-toolbar">
      <p>Send a signed HTTPS request, or a message to Slack or Discord, when something happens on the site. A request that fails is tried again for about 15 hours.</p>
      {!edited && <Button variant="primary" disabled={busy || !hooks} onClick={() => startEdit(blank)}>New webhook</Button>}
    </header>
    {error && <p role="alert">{error} {!hooks && <Button onClick={() => void run(refresh)}>Retry</Button>}</p>}
    {notice && <p role="status">{notice}</p>}
    {secret && <aside class="settings-secret">
      <h2>Signing secret</h2>
      <p>Copy this now. Gesso will not show it again.</p>
      <Input readOnly aria-label="Signing secret" value={secret.value} onFocus={(e) => e.currentTarget.select()} />
      <div class="settings-actions">
        <Button variant="primary" onClick={() => void copyText(secret.value).then((ok) => setNotice(ok ? 'Secret copied.' : 'Select the secret and copy it manually.'))}>Copy secret</Button>
        <Button onClick={() => setSecret(undefined)}>I’ve saved it</Button>
      </div>
    </aside>}
    {edited && !edited.id && form}
    {!hooks && busy && <p role="status">Loading webhooks…</p>}
    {hooks?.length === 0 && !edited && <p>No webhooks yet.</p>}
    {hooks && hooks.length > 0 && <ul class="settings-list">
      {hooks.map((hook) => <li class="settings-card" key={hook.id}>
        <div class="settings-row">
          <div>
            <h2>{hook.url}</h2>
            <p>{hook.enabled ? 'Active' : 'Paused'}{hook.format !== 'gesso' && ' · ' + formatLabel(hook.format)} · {hook.events.map(eventLabel).join(', ')}</p>
          </div>
          <div class="settings-actions">
            <Button disabled={busy} onClick={() => void run(async () => {
              const next = await patchWebhook(hook.id, { enabled: !hook.enabled });
              setHooks((current) => current?.map((item) => item.id === hook.id ? { ...next, secret: undefined } : item));
              setNotice(next.enabled ? 'Webhook resumed.' : 'Webhook paused.');
            })}>{hook.enabled ? 'Pause' : 'Resume'}</Button>
            <Button disabled={busy} onClick={() => void run(async () => {
              const result = await testWebhook(hook.id);
              if (open === hook.id) setLogs(await listDeliveries(hook.id));
              setNotice(result.status === 'success' ? 'Test delivery succeeded.' : 'Test delivery failed.');
            })}>Test delivery</Button>
            <Button disabled={busy} onClick={() => void run(() => showLogs(hook.id))}>
              {open === hook.id ? 'Hide deliveries' : 'Deliveries'}
            </Button>
            <Button disabled={busy} onClick={() => startEdit({ id: hook.id, url: hook.url, events: hook.events, format: hook.format })}>Edit</Button>
            <Button disabled={busy} onClick={() => setPending({
              title: 'Replace secret',
              message: 'Requests are signed with the new secret at once. Whoever checks the old one refuses them until it is replaced there too.',
              action: () => void run(async () => {
                const next = await patchWebhook(hook.id, { rotateSecret: true });
                if (next.secret) setSecret({ id: hook.id, value: next.secret });
              }),
            })}>Replace secret</Button>
            <Button variant="danger" disabled={busy} onClick={() => setPending({
              title: 'Delete webhook',
              message: 'Stop sending events to this URL? Recent delivery history is removed.',
              action: () => void run(async () => {
                await deleteWebhook(hook.id);
                setHooks((current) => current?.filter((item) => item.id !== hook.id));
                if (open === hook.id) { setOpen(''); setLogs(undefined); }
                setNotice('Webhook deleted.');
              }),
            })}>Delete</Button>
          </div>
        </div>
        {edited?.id === hook.id && form}
        {open === hook.id && <div class="settings-deliveries">
          {!logs && busy && <p role="status">Loading deliveries…</p>}
          {logs && logs.length === 0 && <p>No deliveries yet.</p>}
          {logs && logs.length > 0 && <Table caption="Recent deliveries">
            <thead><tr><th scope="col">Event</th><th scope="col">Status</th><th scope="col">Code</th><th scope="col">Attempts</th><th scope="col">When</th><th scope="col">Actions</th></tr></thead>
            <tbody>{logs.map((row) => <tr key={row.id}>
              <td>{eventLabel(row.event)}{row.redeliveryOf && ' · sent again'}</td>
              <td>{deliveryLabel(row)}{row.error ? ' · ' + row.error : ''}
                {row.status === 'pending' && row.attempts > 0 && row.nextAttemptAt !== null && <small> Next attempt {when(row.nextAttemptAt)}</small>}</td>
              <td>{row.responseCode ?? '—'}</td>
              <td>{row.attempts}</td>
              <td><time dateTime={new Date(row.createdAt).toISOString()}>{when(row.createdAt)}</time></td>
              <td><div class="settings-actions">
                <Button disabled={busy} onClick={() => void run(async () => setDetail(await getDelivery(hook.id, row.id)))}>View</Button>
                {row.canRedeliver && <Button disabled={busy} onClick={() => void run(async () => {
                  const again = await redeliver(hook.id, row.id);
                  setLogs((current) => [again, ...(current ?? [])]);
                  setNotice('Queued again.');
                })}>Send again</Button>}
              </div></td>
            </tr>)}</tbody>
          </Table>}
        </div>}
      </li>)}
    </ul>}
  </section>;
}
