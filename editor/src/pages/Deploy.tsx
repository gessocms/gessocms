import { Button, Input } from '../ui/controls';
import { useEffect, useState } from 'preact/hooks';
import { headers } from './api';
import { isRecord } from '../state/guards';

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
};

const labels: Record<Kind, string> = {
  cloudflare: 'Cloudflare Pages',
  netlify: 'Netlify',
  s3: 'S3 / R2',
  webhook: 'Deploy webhook',
};

function when(ms?: number | null) {
  if (!ms) return 'Never';
  return new Date(ms).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });
}

async function read(): Promise<Target[]> {
  const res = await fetch('/api/editor/deploy');
  if (!res.ok) throw new Error();
  const data: unknown = await res.json();
  if (!isRecord(data) || !Array.isArray(data.targets)) throw new Error();
  return data.targets.filter((row): row is Target => isRecord(row) && typeof row.kind === 'string') as Target[];
}

export function Deploy() {
  const [targets, setTargets] = useState<Target[]>([]);
  const [loaded, setLoaded] = useState(false);
  const [failed, fail] = useState(false);
  const [busy, wait] = useState('');
  const [error, setError] = useState('');
  const load = (first = false) => {
    if (first) fail(false);
    void read().then(
      rows => {
        setTargets(rows);
        setLoaded(true);
      },
      () => fail(true),
    );
  };
  useEffect(() => {
    load(true);
    const timer = setInterval(() => load(), 4000);
    return () => clearInterval(timer);
  }, []);

  const save = async (kind: Kind, form: HTMLFormElement) => {
    const data = new FormData(form);
    const body: Record<string, unknown> = { autoDeploy: data.get('autoDeploy') === 'on' };
    for (const [key, value] of data.entries()) {
      if (key === 'autoDeploy') continue;
      const text = String(value).trim();
      if (text) body[key] = text;
    }
    wait(kind);
    setError('');
    try {
      const res = await fetch('/api/editor/deploy/' + kind, {
        method: 'PUT',
        headers: headers(document.cookie),
        body: JSON.stringify(body),
      });
      if (!res.ok) throw new Error();
      load();
    } catch {
      setError('Couldn’t save deploy settings. Check the fields and try again.');
    } finally {
      wait('');
    }
  };

  const deploy = async (kind: Kind) => {
    wait(kind);
    setError('');
    try {
      const res = await fetch('/api/editor/deploy/' + kind + '/now', {
        method: 'POST',
        headers: headers(document.cookie),
        body: '{}',
      });
      if (res.status !== 202 && !res.ok) throw new Error();
      load();
    } catch {
      setError('Couldn’t start a deploy. Publish a page first, then try again.');
    } finally {
      wait('');
    }
  };

  if (failed) return <p role="alert">Couldn’t load deploy settings. Reload to try again.</p>;
  if (!loaded) return <p role="status">Loading deploy settings…</p>;
  const byKind = Object.fromEntries(targets.map(t => [t.kind, t])) as Partial<Record<Kind, Target>>;
  return (
    <div class="deploy-settings">
      <h2>Deploy</h2>
      <p>Push the published static site to a host. Secrets are encrypted at rest with the server secret.</p>
      {error && <p role="alert">{error}</p>}
      {(['cloudflare', 'netlify', 's3', 'webhook'] as const).map(kind => {
        const row = byKind[kind];
        return (
          <form key={kind} class="deploy-card" onSubmit={e => { e.preventDefault(); void save(kind, e.currentTarget); }}>
            <h3>{labels[kind]}</h3>
            {kind === 'cloudflare' && <>
              <label>Account ID<Input name="accountId" defaultValue={row?.config.accountId} autoComplete="off" /></label>
              <label>Project or script<Input name="project" defaultValue={row?.config.project} autoComplete="off" /></label>
              <label>API token<Input name="token" type="password" placeholder={row?.hint ? `saved · ${row.hint}` : ''} autoComplete="off" /></label>
            </>}
            {kind === 'netlify' && <>
              <label>Site ID<Input name="siteId" defaultValue={row?.config.siteId} autoComplete="off" /></label>
              <label>Personal access token<Input name="token" type="password" placeholder={row?.hint ? `saved · ${row.hint}` : ''} autoComplete="off" /></label>
            </>}
            {kind === 's3' && <>
              <label>Endpoint<Input name="endpoint" defaultValue={row?.config.endpoint} autoComplete="off" /></label>
              <label>Bucket<Input name="bucket" defaultValue={row?.config.bucket} autoComplete="off" /></label>
              <label>Region<Input name="region" defaultValue={row?.config.region || 'auto'} autoComplete="off" /></label>
              <label>Prefix<Input name="prefix" defaultValue={row?.config.prefix} autoComplete="off" /></label>
              <label>Access key<Input name="accessKey" autoComplete="off" /></label>
              <label>Secret key<Input name="secretKey" type="password" autoComplete="off" /></label>
            </>}
            {kind === 'webhook' && <>
              <label>Trigger URL<Input name="url" defaultValue={row?.config.url} autoComplete="off" /></label>
              <label>Bearer token (optional)<Input name="token" type="password" placeholder={row?.hint ? `saved · ${row.hint}` : ''} autoComplete="off" /></label>
            </>}
            <label class="check"><input type="checkbox" name="autoDeploy" defaultChecked={row?.autoDeploy} /> Auto-deploy on publish</label>
            <p role="status">{row?.lastStatus === 'running' ? 'Deploying…'
              : row?.lastStatus === 'failed' ? `Last deploy failed${row.lastError ? `: ${row.lastError}` : ''}`
              : `Last deploy: ${when(row?.lastDeployedAt)}`}</p>
            <div class="deploy-actions">
              <Button type="submit" disabled={busy === kind}>{busy === kind ? 'Saving…' : 'Save'}</Button>
              <Button type="button" variant="primary" disabled={busy === kind || !row?.configured}
                onClick={() => void deploy(kind)}>Deploy now</Button>
            </div>
          </form>
        );
      })}
    </div>
  );
}
