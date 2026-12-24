import { useEffect, useState } from 'preact/hooks';
import { fetchStatus } from '../auth/api';
import { csrfFromCookie, isRecord } from '../auth/webauthn';
import { Button, Dialog, Input } from '../ui/controls';
import { SHOWN_ONCE, useUnsaved } from '../ui/unsaved';
import { MEMBER } from './memberSessionsWords';

const ROLES = [['owner', 'Owners'], ['editor', 'Editors'], ['contributor', 'Contributors'], ['reviewer', 'Reviewers'], ['viewer', 'Viewers']] as const;
const POLICY = 'two-factor/policy';

/** Errors keep the server's own words when it says what to do. */
async function request(path: string, method = 'GET', body?: object): Promise<unknown> {
  const res = await fetch('/api/auth/' + path, {
    method, headers: { 'content-type': 'application/json', 'x-csrf-token': csrfFromCookie(document.cookie) },
    body: body && JSON.stringify(body),
  });
  const data: unknown = await res.json().catch(() => null);
  if (res.ok) return data;
  const said = res.status > 400 && res.status !== 500 && isRecord(data) ? data.message : '';
  throw new Error(typeof said === 'string' && said ? said : 'That didn’t work. Reload and try again.');
}

/** The key sits after `#`, so it never reaches a server log. The query makes the browser load the page anew. */
export const resetLink = (origin: string, token: string) => `${origin}/editor/?reset#${token}`;

export const withRole = (roles: string[], role: string, on: boolean) =>
  on ? [...roles.filter((r) => r !== role), role] : roles.filter((r) => r !== role);

export function ResetLink({ id, name, twoFactor, close }: { id: string; name: string; twoFactor: boolean; close: () => void }) {
  /** The provider that is required, which can change while the team is on screen. */
  const [provider, setProvider] = useState('');
  useEffect(() => void fetchStatus().then(({ sso }) => setProvider(sso?.required ? sso.label : ''), () => {}), []);
  const [both, setBoth] = useState(false);
  const [link, setLink] = useState('');
  const [copied, setCopied] = useState(false);
  const { mayClose } = useUnsaved(!!link && !copied, SHOWN_ONCE);
  const dismiss = () => { if (mayClose()) close(); };
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState('');
  const [error, setError] = useState('');

  async function create() {
    setBusy(true);
    setError('');
    try {
      const data = await request(`users/${encodeURIComponent(id)}/reset`, 'POST', { removeTwoFactor: both });
      if (!isRecord(data) || typeof data.token !== 'string') throw new Error('Unexpected response from the server.');
      setLink(resetLink(location.origin, data.token));
    } catch (e) {
      setError(e instanceof Error ? e.message : 'That didn’t work. Reload and try again.');
    } finally {
      setBusy(false);
    }
  }

  async function end() {
    setBusy(true);
    setError('');
    try {
      const data = await request(`users/${encodeURIComponent(id)}/logout`, 'POST', {});
      setNotice(MEMBER.ended(isRecord(data) && typeof data.ended === 'number' ? data.ended : 0));
    } catch (e) {
      setError(e instanceof Error ? e.message : MEMBER.failed);
    } finally {
      setBusy(false);
    }
  }

  return <Dialog title="Reset sign-in" onDismiss={dismiss}>
    {link ? <>
      <p>Give this link to {name} privately. It works once and expires in 24 hours.</p>
      <Input readOnly aria-label="Reset link" value={link} onFocus={e => e.currentTarget.select()} onCopy={() => setCopied(true)} />
    </> : <>
      <p>{provider ? MEMBER.resetWith(name, provider) : MEMBER.reset(name)}</p>
      {twoFactor && <label class="access-choice"><input type="checkbox" checked={both} disabled={busy}
        onChange={e => setBoth(e.currentTarget.checked)} /> Also turn off two-step sign-in, for a lost phone</label>}
      <p class="access-end">{MEMBER.hint(name)} <Button disabled={busy} onClick={() => void end()}>{MEMBER.signOut}</Button></p>
    </>}
    {error && <p role="alert">{error}</p>}
    {notice && <p role="status">{notice}</p>}
    <div class="confirm-actions">
      <Button disabled={busy} onClick={dismiss}>{link ? 'Done' : 'Cancel'}</Button>
      {link ? <Button variant="primary" onClick={async () => {
        try { await navigator.clipboard.writeText(link); setCopied(true); setNotice('Link copied.'); }
        catch { setNotice('Select the link and copy it manually.'); }
      }}>Copy link</Button>
        : <Button variant="primary" disabled={busy} onClick={() => void create()}>Create link</Button>}
    </div>
  </Dialog>;
}

type Rules = typeof import('./SignInRules').SignInRules;

/** Sessions and the identity provider: set once, so they load when an owner looks. */
export function MoreRules({ me }: { me: string }) {
  const [Rules, setRules] = useState<Rules | null>(null);
  const [error, setError] = useState('');
  if (Rules) return <Rules me={me} />;
  return <p>
    <Button onClick={() => {
      setError('');
      const url = './signInRules.js';
      void (import.meta.env.DEV ? import('./SignInRules') : import(/* @vite-ignore */ url)).then(
        (m) => setRules(() => m.SignInRules), () => setError(MEMBER.failed));
    }}>{MEMBER.rules}</Button>
    {error && <span role="alert"> {error}</span>}
  </p>;
}

export function TwoStepPolicy() {
  const [roles, setRoles] = useState<string[]>();
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState('');
  const [error, setError] = useState('');

  async function run(next?: string[]) {
    setBusy(true);
    setNotice('');
    setError('');
    try {
      const data = await request(POLICY, next ? 'PUT' : 'GET', next && { roles: next });
      if (!isRecord(data) || !Array.isArray(data.roles)) throw new Error('Unexpected response from the server.');
      setRoles(data.roles.map(String));
      if (next) setNotice('Saved.');
    } catch (e) {
      setError(e instanceof Error ? e.message : 'That didn’t work. Reload and try again.');
    } finally {
      setBusy(false);
    }
  }
  useEffect(() => void run(), []);

  return <fieldset class="access-policy">
    <legend>Require two-step sign-in</legend>
    <p>People with these roles need a passkey, or a password and a code from an app on their phone. Anyone without it sets it up the next time they open Gesso.</p>
    {roles && ROLES.map(([role, label]) => <label class="access-choice" key={role}>
      <input type="checkbox" checked={roles.includes(role)} disabled={busy} onChange={e => {
        const on = e.currentTarget.checked;
        // The server decides; show its answer, not the click.
        e.currentTarget.checked = !on;
        void run(withRole(roles, role, on));
      }} /> {label}
    </label>)}
    {error && <p role="alert">{error}</p>}
    {notice && <p role="status">{notice}</p>}
  </fieldset>;
}
