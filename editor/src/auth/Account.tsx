import { useEffect, useRef, useState } from 'preact/hooks';
import { PasswordAccess } from './PasswordAccess';
import { call, createInvite, Explained } from './api';
import { INVITE_ROLES, isInviteRole, roleLabel, type InviteRole } from './roles';
import type { AccountInfo } from './Devices';
import { can } from '../state/role';
import { SHOWN_ONCE, useUnsaved, useUnsavedInside } from '../ui/unsaved';
import { isRecord } from './webauthn';

function isAccount(data: unknown): data is AccountInfo {
  const item = (v: unknown) => isRecord(v) && typeof v.id === 'string' && typeof v.label === 'string' && typeof v.created === 'number';
  return isRecord(data) && typeof data.name === 'string' && typeof data.displayName === 'string' &&
    typeof data.role === 'string' && Array.isArray(data.keys) && Array.isArray(data.devices) &&
    (data.email === null || data.email === undefined || typeof data.email === 'string') &&
    (data.sso === undefined || (isRecord(data.sso) && typeof data.sso.label === 'string' && typeof data.sso.connected === 'boolean')) &&
    (data.passwordEnabled === undefined || typeof data.passwordEnabled === 'boolean') &&
    [data.connections, data.stoppedConnections].every(n => n === undefined || typeof n === 'number') &&
    data.keys.every(k => item(k) && (k.used === null || typeof k.used === 'number')) &&
    data.devices.every(d => item(d) && typeof d.current === 'boolean' && typeof d.expires === 'number');
}

export function Account({ close }: { close: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [Panel, setPanel] = useState<typeof import('./Devices').Devices | null>(null);
  const [Preferences, setPreferences] = useState<typeof import('../pages/Preferences').Preferences | null>(null);
  const [view, setView] = useState<'profile' | 'keys'>('profile');
  const [settings, setSettings] = useState(false);
  const [Sessions, setSessions] = useState<typeof import('./Sessions').Sessions | null>(null);
  const [Sso, setSso] = useState<typeof import('./Sso').SsoAccount | null>(null);
  const [TwoStep, setTwoStep] = useState<typeof import('./TwoFactor').TwoFactor | null>(null);
  const [user, setUser] = useState<AccountInfo | null>(null);
  const [role, setRole] = useState<InviteRole>('viewer');
  const [link, setLink] = useState('');
  const [copied, setCopied] = useState(false);
  useUnsaved(!!link && !copied, SHOWN_ONCE);
  const { mayClose, done } = useUnsavedInside();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');

  const refresh = async () => {
    setUser(await call('/account', undefined, isAccount));
  };
  useEffect(() => {
    dialog.current?.showModal();
    void refresh().catch(() => setError('Couldn’t load your account. Reload to sign in again.'));
  }, []);

  const open = (tab: typeof view) => run(async () => {
    const url = './devices.js?v=2';
    const [mod] = await Promise.all([
      import.meta.env.DEV ? import('./Devices') : import(/* @vite-ignore */ url),
      refresh(),
    ]);
    setView(tab);
    setPanel(() => mod.Devices);
  }, 'Couldn’t open settings. Try again.');

  const openPreferences = () => run(async () => {
    const url = './preferences.js';
    const mod = import.meta.env.DEV ? await import('../pages/Preferences') : await import(/* @vite-ignore */ url);
    setPreferences(() => mod.Preferences);
  }, 'Couldn’t open settings. Try again.');
  const openSessions = () => run(async () => {
    const url = './sessions.js';
    const [mod] = await Promise.all([
      import.meta.env.DEV ? import('./Sessions') : import(/* @vite-ignore */ url),
      refresh(),
    ]);
    setSessions(() => mod.Sessions);
  }, 'Couldn’t open settings. Try again.');
  const openSso = () => run(async () => {
    const url = './sso.js';
    const mod = await (import.meta.env.DEV ? import('./Sso') : import(/* @vite-ignore */ url));
    setSso(() => mod.SsoAccount);
  }, 'Couldn’t open settings. Try again.');
  const home = !Sessions && !Sso && !Panel && !Preferences && !TwoStep && !settings;

  async function run(action: () => Promise<void>, message: string) {
    setBusy(true);
    setError('');
    try {
      await action();
    } catch (e) {
      setError(e instanceof Explained ? e.message : message);
    } finally {
      setBusy(false);
    }
  }

  return (
    <dialog class="account" ref={dialog} aria-labelledby="account-title" onClose={() => {
      if (!mayClose()) return dialog.current?.showModal();
      done();
      close();
    }}>
      <header>
        <h2 id="account-title">Account settings</h2>
        <button aria-label="Close account" onClick={() => dialog.current?.close()}>×</button>
      </header>
      {user ? <>
        <div class="identity">
          <span aria-hidden="true">{Array.from(user.displayName)[0]}</span>
          <p><strong>{user.displayName}</strong><small>{roleLabel(user.role)}</small></p>
          {home && <button disabled={busy} onClick={() => open('profile')}>Edit profile</button>}
        </div>
        {user.demo && !Preferences && <p>{user.demo}</p>}
        {Panel ? <Panel view={view} user={user} refresh={refresh} back={() => setPanel(null)} /> :
          Sessions ? <Sessions user={user} refresh={refresh} back={() => setSessions(null)} /> :
          Sso ? <Sso back={() => { setSso(null); void run(refresh, 'Reopen your account to refresh settings.'); }} /> :
          Preferences ? <Preferences back={() => setPreferences(null)} /> :
          TwoStep ? <TwoStep back={() => setTwoStep(null)} /> :
          settings ? <>
            <p>Account name · <strong>{user.name}</strong></p>
            <PasswordAccess mode="settings" back={() => {
              setSettings(false);
              void run(refresh, 'Reopen your account to refresh settings.');
            }} />
          </> : <>
            <button class="security-link" disabled={busy} onClick={() => open('keys')}>Passkeys <span>{user.keys.length} ›</span></button>
            <button class="security-link" disabled={busy} onClick={openSessions}>Devices <span>{user.devices.length} ›</span></button>
            {user.sso && <button class="security-link" disabled={busy} onClick={openSso}>{user.sso.label} <span>{user.sso.connected ? 'Connected' : 'Connect'} ›</span></button>}
            <button class="security-link" onClick={() => setSettings(true)}>Password and recovery →</button>
            <button class="security-link" disabled={busy} onClick={() => run(async () => {
              const url = './twofactor.js?v=2';
              const mod = await (import.meta.env.DEV ? import('./TwoFactor') : import(/* @vite-ignore */ url));
              setTwoStep(() => mod.TwoFactor);
            }, 'Couldn’t open settings. Try again.')}>Two-step sign-in →</button>
            <button class="security-link" disabled={busy} onClick={openPreferences}>Email notifications →</button>
          </>}
        {home && can('manageTeam') && <section>
          <h3>Invite a teammate</h3>
          {link ? <>
            <p>Share this {roleLabel(role).toLowerCase()} link privately. It works once and expires in 72 hours.</p>
            <input aria-label="Invitation link" readOnly value={link} onFocus={e => e.currentTarget.select()} onCopy={() => setCopied(true)} />
            <button disabled={busy} onClick={() => run(async () => {
              await navigator.clipboard.writeText(link);
              setCopied(true);
            }, 'Select the link above and copy it manually.')}>{copied ? 'Copied' : 'Copy link'}</button>
          </> : <>
            <label>Access
              <select value={role} disabled={busy} onChange={e => {
                if (isInviteRole(e.currentTarget.value)) setRole(e.currentTarget.value);
              }}>
                {INVITE_ROLES.map(r => <option key={r.role} value={r.role}>{r.label} · {r.detail}</option>)}
              </select>
            </label>
            <button disabled={busy} onClick={() => run(async () => setLink(await createInvite(role)),
              'Couldn’t create an invitation. Try again.')}>Create invite link</button>
          </>}
          {location.hostname === 'localhost' && <p>Local site · Open the link on this computer in a signed-out browser profile.</p>}
        </section>}
      </> : !error && <p>Loading account…</p>}
      {error && <p role="alert">{error}</p>}
    </dialog>
  );
}
