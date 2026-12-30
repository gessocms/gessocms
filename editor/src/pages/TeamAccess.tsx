import { messageOf } from '../api/message';
import { useEffect, useState } from 'preact/hooks';
import { fetchStatus } from '../auth/api';
import { csrfFromCookie } from '../api/csrf';
import { isRecord } from '../auth/webauthn';
import { Button, Dialog, Input } from '../ui/controls';
import { SHOWN_ONCE, useUnsaved } from '../ui/unsaved';
import { MEMBER } from './memberSessionsWords';
import { Problem } from '../ui/loaded';
import { loadOwnRoles, type Roles } from './roleChoice';
import { t } from '../words';

const ROLES = [['owner', t('pages.TeamAccess.owners')], ['editor', t('pages.TeamAccess.editors')], ['contributor', t('pages.TeamAccess.contributors')], ['reviewer', t('pages.TeamAccess.reviewers')], ['viewer', t('pages.TeamAccess.viewers')], ['custom', t('pages.TeamAccess.own_roles')]] as const;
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
  throw new Error(typeof said === 'string' && said ? said : t('pages.TeamAccess.that_didnt_work_reload_and'));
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
      if (!isRecord(data) || typeof data.token !== 'string') throw new Error(t('pages.TeamAccess.unexpected_response_from_the_server'));
      setLink(resetLink(location.origin, data.token));
    } catch (e) {
      setError(messageOf(e));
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
      setError(messageOf(e));
    } finally {
      setBusy(false);
    }
  }

  return <Dialog title={t('pages.TeamAccess.reset_sign_in')} onDismiss={dismiss}>
    {link ? <>
      <p>{t('pages.TeamAccess.give_this_link_to_privately', { name })}</p>
      <Input readOnly aria-label={t('pages.TeamAccess.reset_link')} value={link} onFocus={e => e.currentTarget.select()} onCopy={() => setCopied(true)} />
    </> : <>
      <p>{provider ? MEMBER.resetWith(name, provider) : MEMBER.reset(name)}</p>
      {twoFactor && <label class="access-choice"><input type="checkbox" checked={both} disabled={busy}
        onChange={e => setBoth(e.currentTarget.checked)} /> {t('pages.TeamAccess.also_turn_off_two_step')}</label>}
      <p class="access-end">{MEMBER.hint(name)} <Button disabled={busy} onClick={() => void end()}>{MEMBER.signOut}</Button></p>
    </>}
    {error && <Problem>{error}</Problem>}
    {notice && <p role="status">{notice}</p>}
    <div class="confirm-actions">
      <Button disabled={busy} onClick={dismiss}>{link ? t('pages.TeamAccess.done') : t('pages.TeamAccess.cancel')}</Button>
      {link ? <Button variant="primary" onClick={async () => {
        try { await navigator.clipboard.writeText(link); setCopied(true); setNotice(t('pages.TeamAccess.link_copied')); }
        catch { setNotice(t('pages.TeamAccess.select_the_link_and_copy')); }
      }}>{t('pages.TeamAccess.copy_link')}</Button>
        : <Button variant="primary" disabled={busy} onClick={() => void create()}>{t('pages.TeamAccess.create_link')}</Button>}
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

type OwnRoles = typeof import('./OwnRoles').OwnRoles;

/** Roles of the site's own: they load when an owner looks. */
export function SiteRoles({ changed }: { changed: (roles: Roles) => void }) {
  const [List, setList] = useState<OwnRoles | null>(null);
  const [error, setError] = useState('');
  if (List) return <List changed={changed} />;
  return <p>
    <Button onClick={() => {
      setError('');
      void loadOwnRoles().then((m) => setList(() => m.OwnRoles), () => setError(MEMBER.failed));
    }}>{t('pages.Team.own_roles')}</Button>
    {error && <span role="alert"> {error}</span>}
  </p>;
}

export function TwoStepPolicy({ own = false }: { own?: boolean }) {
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
      if (!isRecord(data) || !Array.isArray(data.roles)) throw new Error(t('pages.TeamAccess.unexpected_response_from_the_server'));
      setRoles(data.roles.map(String));
      if (next) setNotice(t('pages.TeamAccess.saved'));
    } catch (e) {
      setError(messageOf(e));
    } finally {
      setBusy(false);
    }
  }
  useEffect(() => void run(), []);

  return <fieldset class="access-policy">
    <legend>{t('pages.TeamAccess.require_two_step_sign_in')}</legend>
    <p>{t('pages.TeamAccess.people_with_these_roles_need')}</p>
    {roles && ROLES.filter(([role]) => role !== 'custom' || own || roles.includes(role)).map(([role, label]) => <label class="access-choice" key={role}>
      <input type="checkbox" checked={roles.includes(role)} disabled={busy} onChange={e => {
        const on = e.currentTarget.checked;
        // The server decides; show its answer, not the click.
        e.currentTarget.checked = !on;
        void run(withRole(roles, role, on));
      }} /> {label}
    </label>)}
    {error && <Problem>{error}</Problem>}
    {notice && <p role="status">{notice}</p>}
  </fieldset>;
}
