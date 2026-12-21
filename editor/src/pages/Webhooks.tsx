import { useEffect, useState } from 'preact/hooks';
import { Button, Dialog, Input, Table } from '../ui/controls';
import {
  createWebhook,
  deleteWebhook,
  deliveryLabel,
  eventLabel,
  listDeliveries,
  listWebhooks,
  patchWebhook,
  testWebhook,
  WEBHOOK_EVENTS,
  type Delivery,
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

export function Webhooks() {
  const [hooks, setHooks] = useState<Webhook[]>();
  const [url, setUrl] = useState('');
  const [events, setEvents] = useState<string[]>(['page.published']);
  const [creating, setCreating] = useState(false);
  const [secret, setSecret] = useState<{ id: string; value: string }>();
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

  function toggleEvent(id: string) {
    setEvents((current) => current.includes(id) ? current.filter((e) => e !== id) : [...current, id]);
  }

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

  return <section class="settings-panel">
    {pending && <Dialog title={pending.title} onDismiss={() => setPending(undefined)}>
      <p>{pending.message}</p>
      <div class="confirm-actions">
        <Button onClick={() => setPending(undefined)}>Cancel</Button>
        <Button variant="danger" onClick={() => { setPending(undefined); pending.action(); }}>{pending.title}</Button>
      </div>
    </Dialog>}
    <header class="settings-toolbar">
      <p>Send signed HTTPS requests when pages publish or a form is submitted. The signing secret is shown once.</p>
      {!creating && <Button variant="primary" disabled={busy || !hooks} onClick={() => { setCreating(true); setNotice(''); }}>New webhook</Button>}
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
    {creating && <form class="settings-card" onSubmit={(event) => {
      event.preventDefault();
      void run(async () => {
        const hook = await createWebhook({ url: url.trim(), events });
        setHooks((current) => [...(current ?? []), { ...hook, secret: undefined }]);
        if (hook.secret) setSecret({ id: hook.id, value: hook.secret });
        setUrl('');
        setEvents(['page.published']);
        setCreating(false);
        setNotice('Webhook created.');
      });
    }}>
      <h2>New webhook</h2>
      <label>Endpoint URL
        <Input required type="url" value={url} placeholder="https://" onInput={(e) => setUrl(e.currentTarget.value)} />
      </label>
      <fieldset class="settings-events">
        <legend>Events</legend>
        {WEBHOOK_EVENTS.map((event) => <label key={event.id}>
          <input type="checkbox" checked={events.includes(event.id)} onChange={() => toggleEvent(event.id)} />
          {event.label}
        </label>)}
      </fieldset>
      <div class="settings-actions">
        <Button onClick={() => setCreating(false)}>Cancel</Button>
        <Button variant="primary" type="submit" disabled={busy || !url.trim() || events.length === 0}>Create webhook</Button>
      </div>
    </form>}
    {!hooks && busy && <p role="status">Loading webhooks…</p>}
    {hooks?.length === 0 && !creating && <p>No webhooks yet.</p>}
    {hooks && hooks.length > 0 && <ul class="settings-list">
      {hooks.map((hook) => <li class="settings-card" key={hook.id}>
        <div class="settings-row">
          <div>
            <h2>{hook.url}</h2>
            <p>{hook.enabled ? 'Active' : 'Paused'} · {hook.events.map(eventLabel).join(', ')}</p>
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
        {open === hook.id && <div class="settings-deliveries">
          {!logs && busy && <p role="status">Loading deliveries…</p>}
          {logs && logs.length === 0 && <p>No deliveries yet.</p>}
          {logs && logs.length > 0 && <Table caption="Recent deliveries">
            <thead><tr><th scope="col">Event</th><th scope="col">Status</th><th scope="col">Code</th><th scope="col">Attempts</th><th scope="col">When</th></tr></thead>
            <tbody>{logs.map((row) => <tr key={row.id}>
              <td>{eventLabel(row.event)}</td>
              <td>{deliveryLabel(row.status)}{row.error ? ' · ' + row.error : ''}</td>
              <td>{row.responseCode ?? '—'}</td>
              <td>{row.attempts}</td>
              <td><time dateTime={new Date(row.createdAt).toISOString()}>{when(row.createdAt)}</time></td>
            </tr>)}</tbody>
          </Table>}
        </div>}
      </li>)}
    </ul>}
  </section>;
}
