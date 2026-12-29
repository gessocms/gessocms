import { useEffect, useRef, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { request, RequestError } from '../api/request';
import { isRecord } from '../state/guards';
import { Button, Dialog, Input } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { useUnsaved } from '../ui/unsaved';
import { AddressPrompt } from './Address';
import { deployLine, type DeployRun, type Site } from './liveApi';
import { LoadError, Problem } from '../ui/loaded';
import { readable } from '../ui/time';
import { Skeleton } from '../ui/kit';
import { t } from '../words';

type Kind = 'cloudflare' | 'workers' | 'netlify' | 's3' | 'webhook';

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
    kind: 'cloudflare', name: t('pages.Deploy.cloudflare_pages'), about: t('pages.Deploy.sends_the_site_to_a'),
    fields: [
      { name: 'accountId', label: t('pages.Deploy.account_id') },
      { name: 'project', label: t('pages.Deploy.project_name') },
      { name: 'token', label: t('pages.Deploy.api_token'), secret: true, hint: t('pages.Deploy.needs_the_permission_cloudflare_pages') },
    ],
  },
  {
    kind: 'workers', name: t('pages.Deploy.cloudflare_workers'), about: t('pages.Deploy.sends_the_site_to_a_3'),
    fields: [
      { name: 'accountId', label: t('pages.Deploy.account_id') },
      { name: 'script', label: t('pages.Deploy.name_of_the_worker'), hint: t('pages.Deploy.made_with_the_first_deploy') },
      { name: 'token', label: t('pages.Deploy.api_token'), secret: true, hint: t('pages.Deploy.needs_the_permission_workers_scripts') },
      { name: 'bucket', label: t('pages.Deploy.r2_bucket_for_large_files'), optional: true, hint: t('pages.Deploy.films_and_files_over_25') },
      { name: 'accessKey', label: t('pages.Deploy.access_key_for_r2'), secret: true, optional: true },
      { name: 'secretKey', label: t('pages.Deploy.secret_key_for_r2'), secret: true, optional: true },
    ],
  },
  {
    kind: 'netlify', name: t('pages.Deploy.netlify'), about: t('pages.Deploy.sends_the_site_to_a_2'),
    fields: [
      { name: 'siteId', label: t('pages.Deploy.project_id'), hint: t('pages.Deploy.shown_in_netlify_under_project') },
      { name: 'token', label: t('pages.Deploy.personal_access_token'), secret: true },
    ],
  },
  {
    kind: 's3', name: t('pages.Deploy.s3_or_r2'), about: t('pages.Deploy.copies_the_site_to_a'),
    fields: [
      { name: 'endpoint', label: t('pages.Deploy.endpoint'), hint: t('pages.Deploy.for_example_httpss3eu_west_1amazonawscom') },
      { name: 'bucket', label: t('pages.Deploy.bucket') },
      { name: 'region', label: t('pages.Deploy.region'), preset: 'auto' },
      {
        name: 'prefix', label: t('pages.Deploy.folder_in_the_bucket'), optional: true,
        hint: t('pages.Deploy.gesso_removes_files_it_did'),
      },
      { name: 'accessKey', label: t('pages.Deploy.access_key'), secret: true },
      { name: 'secretKey', label: t('pages.Deploy.secret_key'), secret: true },
    ],
  },
  {
    kind: 'webhook', name: t('pages.Deploy.deploy_webhook'), about: t('pages.Deploy.calls_an_address_after_publishing'),
    fields: [
      { name: 'url', label: t('pages.Deploy.address_to_call') },
      { name: 'token', label: t('pages.Deploy.bearer_token'), secret: true, optional: true },
    ],
  },
];


/** How a host is doing, in one line and as a colour. */
export function describe(row?: Target): [state: string, text: string] {
  if (!row?.configured) return ['off', t('pages.Deploy.not_set_up')];
  if (row.lastStatus === 'running') {
    return ['running', deployLine({ state: 'running', kind: row.kind, progress: row.progress })];
  }
  if (row.lastStatus === 'failed') return ['failed', t('pages.Deploy.last_deploy_failed', { lastError: row.lastError ?? '' }).trim()];
  if (row.outdated && row.lastDeployedAt) return ['waiting', t('pages.Deploy.new_changes_are_not_sent', { lastDeployedAt: readable(row.lastDeployedAt) })];
  return row.lastDeployedAt ? ['ok', t('pages.Deploy.deployed', { lastDeployedAt: readable(row.lastDeployedAt) })] : ['off', t('pages.Deploy.ready_never_deployed')];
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
    throw new Error(refused ? t('pages.Deploy.the_server_said', { problem, message: messageOf(cause) }) : t('pages.Deploy.try_again', { problem }));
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
    await send(host.kind, 'PUT', body, t('pages.Deploy.the_settings_were_not_saved'));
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
        <Button aria-expanded={open} aria-label={`${open ? t('pages.Deploy.close') : row?.configured ? t('pages.Deploy.settings') : t('pages.Deploy.set_up')}: ${host.name}`} onClick={toggle}>
          {open ? t('pages.Deploy.close') : row?.configured ? t('pages.Deploy.settings') : t('pages.Deploy.set_up')}
        </Button>
        {row?.configured && <Button variant="primary" disabled={!!busy || state === 'running'} aria-label={t('pages.Deploy.deploy_to', { name: host.name })}
          onClick={() => void run('deploy', deploy)}>{state === 'running' ? t('pages.Deploy.deploying') : t('pages.Deploy.deploy_now')}</Button>}
      </div>
    </div>
    {row?.progress && state === 'running' && row.progress.total > 0 &&
      <progress aria-label={t('pages.Deploy.files_sent_to', { name: host.name })} max={row.progress.total} value={row.progress.done} />}
    {errors.rest()}
    {open && <form class="settings-fields" onInput={() => type(true)} onSubmit={e => { e.preventDefault(); void save(e.currentTarget); }}>
      {host.fields.map(f => <label key={f.name}>{f.label}{f.optional ? t('pages.Deploy.optional') : ''}
        <Input name={f.name} type={(f.secret ? 'password' : 'text') as 'text'} autocomplete="off" spellcheck={false}
          required={!f.optional && !(f.secret && row?.configured)}
          defaultValue={f.secret ? undefined : row?.config[f.name] ?? f.preset}
          placeholder={f.secret && row?.hint ? t('pages.Deploy.saved_leave_empty_to_keep', { hint: row.hint }) : undefined}
          {...errors.at(f.name)} />
        {errors.note(f.name)}
        {f.hint && <small>{f.hint}</small>}
      </label>)}
      <label class="check"><input type="checkbox" name="autoDeploy" defaultChecked={row?.autoDeploy ?? true} /> {t('pages.Deploy.deploy_whenever_the_live_site')}</label>
      <div class="settings-actions">
        <Button variant="primary" type="submit" disabled={!!busy}>{busy === 'save' ? t('pages.Deploy.saving') : t('pages.Deploy.save')}</Button>
        <small>{t('pages.Deploy.tokens_and_keys_are_stored')}</small>
      </div>
    </form>}
  </li>;
}

export function Deploy({ site, saved }: { site: Site; saved: (site: Site) => void }) {
  const [targets, setTargets] = useState<Target[]>();
  const [failed, fail] = useState(false);
  const [asking, ask] = useState<Kind>();
  const here = useRef<HTMLElement>(null);
  // Whoever came to choose a host begins here, and not at the top of the settings.
  useEffect(() => {
    if (!targets || new URLSearchParams(location.search).get('part') !== 'deploy') return;
    history.replaceState(history.state, '', '?tab=Site%20settings');
    here.current?.scrollIntoView?.({ block: 'start' });
    here.current?.querySelector('h2')?.focus({ preventScroll: true });
  }, [!targets]);
  const load = () => read().then(rows => { setTargets(rows); fail(false); }, () => fail(true));
  const running = targets?.some(t => t.lastStatus === 'running');
  useEffect(() => {
    void load();
    const timer = setInterval(() => { if (!document.hidden) void load(); }, running ? 1000 : 6000);
    return () => clearInterval(timer);
  }, [running]);
  const start = async (kind: Kind) => {
    await send(kind + '/now', 'POST', {}, t('pages.Deploy.the_deploy_did_not_start'));
    await load();
  };
  if (!targets) {
    return failed
      ? <LoadError retry={() => void load()}>{t('pages.Deploy.couldnt_load_the_deploy_settings')}</LoadError>
      : <Skeleton label={t('pages.Deploy.loading_deploy_settings')} />;
  }
  return <section class="settings-section" ref={here}>
    <header>
      <h2 tabIndex={-1}>{t('pages.Deploy.deploy')}</h2>
      <p>{t('pages.Deploy.gesso_serves_the_live_site')}</p>
      <p>{t('pages.Deploy.forms_need_gesso')}</p>
    </header>
    {asking && <Dialog class="address-dialog" title={t('pages.Deploy.deploy_without_a_public_address')} onDismiss={() => ask(undefined)}>
      <AddressPrompt siteId={site.id} owner saved={next => { saved(next); ask(undefined); void start(asking); }} />
      <div class="confirm-actions">
        <Button onClick={() => ask(undefined)}>{t('pages.Deploy.cancel')}</Button>
        <Button onClick={() => { ask(undefined); void start(asking); }}>{t('pages.Deploy.deploy_without_it')}</Button>
      </div>
    </Dialog>}
    {failed && <Problem>{t('pages.Deploy.the_connection_was_interrupted_what')}</Problem>}
    <ul class="settings-list">
      {HOSTS.map(host => <HostCard key={host.kind} host={host} row={targets.find(t => t.kind === host.kind)} reload={load}
        deploy={async () => {
          if (site.effectiveUrl || host.kind === 'webhook') await start(host.kind);
          else ask(host.kind);
        }} />)}
    </ul>
  </section>;
}
