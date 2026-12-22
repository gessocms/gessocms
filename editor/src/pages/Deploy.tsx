import { useEffect, useState } from 'preact/hooks';
import { request, RequestError } from '../api/request';
import { isRecord } from '../state/guards';
import { Button, Dialog, Input } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { useUnsaved } from '../ui/unsaved';
import { AddressPrompt } from './Address';
import { deployLine, type DeployRun, type Site } from './liveApi';

type Kind = 'cloudflare' | 'netlify' | 's3' | 'webhook';

type Target = {
  kind: Kind;
  config: Record<string, string>;
  configured: boolean;
  hint?: string;
  autoDeploy: boolean;
  lastStatus?: string | null;
  lastError?: string | null;
  lastDeployedAt?: number | null;
  /** The live site changed since this host last got a copy. */
  outdated?: boolean;
  progress?: DeployRun['progress'];
};

type Field = { name: string; label: string; secret?: boolean; optional?: boolean; hint?: string; preset?: string };
type Host = { kind: Kind; name: string; about: string; fields: Field[] };

const HOSTS: Host[] = [
  {
    kind: 'cloudflare', name: 'Cloudflare Pages', about: 'Sends the site to a Pages project you created.',
    fields: [
      { name: 'accountId', label: 'Account ID' },
      { name: 'project', label: 'Project name' },
      { name: 'token', label: 'API token', secret: true, hint: 'Needs the permission “Cloudflare Pages: Edit”.' },
    ],
  },
  {
    kind: 'netlify', name: 'Netlify', about: 'Sends the site to a Netlify project.',
    fields: [
      { name: 'siteId', label: 'Project ID', hint: 'Shown in Netlify under Project configuration.' },
      { name: 'token', label: 'Personal access token', secret: true },
    ],
  },
  {
    kind: 's3', name: 'S3 or R2', about: 'Copies the site to a storage bucket at Amazon, Cloudflare or another provider.',
    fields: [
      { name: 'endpoint', label: 'Endpoint', hint: 'For example, https://s3.eu-west-1.amazonaws.com' },
      { name: 'bucket', label: 'Bucket' },
      { name: 'region', label: 'Region', preset: 'auto' },
      {
        name: 'prefix', label: 'Folder in the bucket', optional: true,
        hint: 'Gesso removes files it did not send from this folder. Without a folder it only touches its own files.',
      },
      { name: 'accessKey', label: 'Access key', secret: true },
      { name: 'secretKey', label: 'Secret key', secret: true },
    ],
  },
  {
    kind: 'webhook', name: 'Deploy webhook', about: 'Calls an address after publishing, so your own build can take over.',
    fields: [
      { name: 'url', label: 'Address to call' },
      { name: 'token', label: 'Bearer token', secret: true, optional: true },
    ],
  },
];

const when = (ms: number) => new Date(ms).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });

/** How a host is doing, in one line and as a colour. */
export function describe(row?: Target): [state: string, text: string] {
  if (!row?.configured) return ['off', 'Not set up'];
  if (row.lastStatus === 'running') {
    return ['running', deployLine({ state: 'running', kind: row.kind, progress: row.progress })];
  }
  if (row.lastStatus === 'failed') return ['failed', `Last deploy failed. ${row.lastError ?? ''}`.trim()];
  if (row.outdated && row.lastDeployedAt) return ['waiting', `New changes are not sent yet. Deployed ${when(row.lastDeployedAt)}`];
  return row.lastDeployedAt ? ['ok', `Deployed ${when(row.lastDeployedAt)}`] : ['off', 'Ready, never deployed'];
}

async function read(): Promise<Target[]> {
  const res = await fetch('/api/editor/deploy');
  if (!res.ok) throw new Error();
  const data: unknown = await res.json();
  if (!isRecord(data) || !Array.isArray(data.targets)) throw new Error();
  return data.targets.filter((row): row is Target => isRecord(row) && typeof row.kind === 'string') as Target[];
}

async function send(path: string, method: string, body: unknown, problem: string): Promise<void> {
  try {
    await request('/deploy/' + path, { method, body });
  } catch (cause) {
    const refused = cause instanceof RequestError && cause.status === 422;
    if (refused && cause.field) throw cause;
    throw new Error(refused ? `${problem} The server said: ${cause.message}.` : `${problem} Try again.`);
  }
}

function HostCard({ host, row, reload, deploy }: { host: Host; row?: Target; reload: () => Promise<void>; deploy: () => Promise<void> }) {
  const [open, show] = useState(false);
  const [busy, wait] = useState('');
  const [typed, type] = useState(false);
  const errors = useFieldErrors();
  const { mayClose } = useUnsaved(typed);
  const [state, text] = describe(row);
  const toggle = () => {
    if (open && !mayClose()) return;
    type(false);
    errors.clear();
    show(!open);
  };
  const run = async (what: string, action: () => Promise<void>) => {
    wait(what);
    errors.clear();
    try {
      await action();
    } catch (cause) {
      errors.fail(cause);
    } finally {
      wait('');
    }
  };
  const save = (form: HTMLFormElement) => run('save', async () => {
    const data = new FormData(form);
    const body: Record<string, unknown> = { autoDeploy: data.get('autoDeploy') === 'on' };
    for (const { name } of host.fields) {
      const value = String(data.get(name)).trim();
      if (value) body[name] = value;
    }
    await send(host.kind, 'PUT', body, 'The settings were not saved.');
    type(false);
    await reload();
    show(false);
  });
  return <li class="settings-card">
    <div class="settings-row">
      <div>
        <h3>{host.name}</h3>
        <p>{host.about}</p>
        {row?.configured && <p class="host-state" data-state={state} role="status">{text}</p>}
      </div>
      <div class="settings-actions">
        <Button aria-expanded={open} aria-label={`${row?.configured ? 'Settings' : 'Set up'}: ${host.name}`} onClick={toggle}>
          {open ? 'Close' : row?.configured ? 'Settings' : 'Set up'}
        </Button>
        {row?.configured && <Button variant="primary" disabled={!!busy || state === 'running'} aria-label={`Deploy to ${host.name}`}
          onClick={() => void run('deploy', deploy)}>{state === 'running' ? 'Deploying…' : 'Deploy now'}</Button>}
      </div>
    </div>
    {row?.progress && state === 'running' && row.progress.total > 0 &&
      <progress aria-label={`Files sent to ${host.name}`} max={row.progress.total} value={row.progress.done} />}
    {errors.rest()}
    {open && <form class="settings-fields" onInput={() => type(true)} onSubmit={e => { e.preventDefault(); void save(e.currentTarget); }}>
      {host.fields.map(f => <label key={f.name}>{f.label}{f.optional ? ' (optional)' : ''}
        <Input name={f.name} type={(f.secret ? 'password' : 'text') as 'text'} autocomplete="off" spellcheck={false}
          required={!f.optional && !(f.secret && row?.configured)}
          defaultValue={f.secret ? undefined : row?.config[f.name] ?? f.preset}
          placeholder={f.secret && row?.hint ? `Saved, ${row.hint}. Leave empty to keep it.` : undefined}
          {...errors.at(f.name)} />
        {errors.note(f.name)}
        {f.hint && <small>{f.hint}</small>}
      </label>)}
      <label class="check"><input type="checkbox" name="autoDeploy" defaultChecked={row?.autoDeploy ?? true} /> Deploy whenever the live site changes</label>
      <div class="settings-actions">
        <Button variant="primary" type="submit" disabled={!!busy}>{busy === 'save' ? 'Saving…' : 'Save'}</Button>
        <small>Tokens and keys are stored encrypted.</small>
      </div>
    </form>}
  </li>;
}

export function Deploy({ site, saved }: { site: Site; saved: (site: Site) => void }) {
  const [targets, setTargets] = useState<Target[]>();
  const [failed, fail] = useState(false);
  const [asking, ask] = useState<Kind>();
  const load = () => read().then(rows => { setTargets(rows); fail(false); }, () => fail(true));
  const running = targets?.some(t => t.lastStatus === 'running');
  useEffect(() => {
    void load();
    const timer = setInterval(() => { if (!document.hidden) void load(); }, running ? 1000 : 6000);
    return () => clearInterval(timer);
  }, [running]);
  const start = async (kind: Kind) => {
    await send(kind + '/now', 'POST', {}, 'The deploy did not start.');
    await load();
  };
  if (!targets) {
    return failed
      ? <p role="alert">Couldn’t load the deploy settings. <Button onClick={() => void load()}>Retry</Button></p>
      : <p role="status">Loading deploy settings…</p>;
  }
  return <section class="settings-section">
    <header>
      <h2>Deploy</h2>
      <p>Gesso serves the live site itself. Add a host here to send it a copy too. Only files that changed are sent.</p>
    </header>
    {asking && <Dialog class="address-dialog" title="Deploy without a public address?" onDismiss={() => ask(undefined)}>
      <AddressPrompt siteId={site.id} owner saved={next => { saved(next); ask(undefined); void start(asking); }} />
      <div class="confirm-actions">
        <Button onClick={() => ask(undefined)}>Cancel</Button>
        <Button onClick={() => { ask(undefined); void start(asking); }}>Deploy without it</Button>
      </div>
    </Dialog>}
    {failed && <p role="alert">The connection was interrupted. What you see may be out of date.</p>}
    <ul class="settings-list">
      {HOSTS.map(host => <HostCard key={host.kind} host={host} row={targets.find(t => t.kind === host.kind)} reload={load}
        deploy={async () => {
          if (site.effectiveUrl || host.kind === 'webhook') await start(host.kind);
          else ask(host.kind);
        }} />)}
    </ul>
  </section>;
}
