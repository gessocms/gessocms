import { useEffect, useRef, useState } from 'preact/hooks';
import { PasswordAccess } from './PasswordAccess';
import { call, createInvite, Explained } from './api';
import { INVITE_ROLES, isInviteRole, roleLabel, type InviteRole } from './roles';
import type { AccountInfo } from './Devices';
import { can } from '../state/role';
import { designWords } from '../words/design';
import { SHOWN_ONCE, useUnsaved, useUnsavedInside } from '../ui/unsaved';
import { savedTheme, saveTheme, type Theme } from '../ui/theme';
import { isRecord } from './webauthn';
import { t } from '../words';

function isAccount(data: unknown): data is AccountInfo {
  const item = (v: unknown) => isRecord(v) && typeof v.id === 'string' && typeof v.label === 'string' && typeof v.created === 'number';
  return isRecord(data) && typeof data.name === 'string' && typeof data.displayName === 'string' &&
    typeof data.role === 'string' && Array.isArray(data.keys) && Array.isArray(data.devices) &&
    (data.email === null || data.email === undefined || typeof data.email === 'string') &&
    (data.passwordEnabled === undefined || typeof data.passwordEnabled === 'boolean') &&
    data.keys.every(k => item(k) && (k.used === null || typeof k.used === 'number')) &&
    data.devices.every(d => item(d) && typeof d.current === 'boolean' && typeof d.expires === 'number');
}

export function Account({ close }: { close: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [Panel, setPanel] = useState<typeof import('./Devices').Devices | null>(null);
  const [Preferences, setPreferences] = useState<typeof import('../pages/Preferences').Preferences | null>(null);
  const [view, setView] = useState<'profile' | 'keys' | 'devices'>('profile');
  const [settings, setSettings] = useState(false);
  const [TwoStep, setTwoStep] = useState<typeof import('./TwoFactor').TwoFactor | null>(null);
  const [user, setUser] = useState<AccountInfo | null>(null);
  const [role, setRole] = useState<InviteRole>('viewer');
  const [design, setDesign] = useState(false);
  const [link, setLink] = useState('');
  const [copied, setCopied] = useState(false);
  useUnsaved(!!link && !copied, SHOWN_ONCE);
  const { mayClose, done } = useUnsavedInside();
  const [theme, setTheme] = useState(savedTheme);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');

  const refresh = async () => {
    setUser(await call('/account', undefined, isAccount));
  };
  useEffect(() => {
    dialog.current?.showModal();
    void refresh().catch(() => setError(t('auth.Account.couldnt_load_your_account_reload')));
  }, []);

  const open = (tab: typeof view) => run(async () => {
    const url = './devices.js?v=2';
    const [mod] = await Promise.all([
      import.meta.env.DEV ? import('./Devices') : import(/* @vite-ignore */ url),
      refresh(),
    ]);
    setView(tab);
    setPanel(() => mod.Devices);
  }, t('auth.Account.couldnt_open_settings_try_again'));

  const openPreferences = () => run(async () => {
    const url = './preferences.js';
    const mod = import.meta.env.DEV ? await import('../pages/Preferences') : await import(/* @vite-ignore */ url);
    setPreferences(() => mod.Preferences);
  }, t('auth.Account.couldnt_open_settings_try_again'));
  const home = !Panel && !Preferences && !TwoStep && !settings;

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
        <h2 id="account-title">{t('auth.Account.account_settings')}</h2>
        <button aria-label={t('auth.Account.close_account')} onClick={() => dialog.current?.close()}>×</button>
      </header>
      {user ? <>
        <div class="identity">
          <span aria-hidden="true">{Array.from(user.displayName)[0]}</span>
          <p><strong>{user.displayName}</strong><small>{roleLabel(user.role)}</small></p>
          {home && <button disabled={busy} onClick={() => open('profile')}>{t('auth.Account.edit_profile')}</button>}
        </div>
        {Panel ? <Panel view={view} user={user} refresh={refresh} back={() => setPanel(null)} /> :
          Preferences ? <Preferences back={() => setPreferences(null)} /> :
          TwoStep ? <TwoStep back={() => setTwoStep(null)} /> :
          settings ? <>
            <p>{t('auth.Account.account_name')} <strong>{user.name}</strong></p>
            <PasswordAccess mode="settings" back={() => {
              setSettings(false);
              void run(refresh, t('auth.Account.reopen_your_account_to_refresh'));
            }} />
          </> : <>
            <button class="security-link" disabled={busy} onClick={() => open('keys')}>{t('auth.Account.passkeys')} <span>{user.keys.length} ›</span></button>
            <button class="security-link" disabled={busy} onClick={() => open('devices')}>{t('auth.Account.devices')} <span>{user.devices.length} ›</span></button>
            <button class="security-link" onClick={() => setSettings(true)}>{t('auth.Account.password_and_recovery')}</button>
            <button class="security-link" disabled={busy} onClick={() => run(async () => {
              const url = './twofactor.js?v=2';
              const mod = await (import.meta.env.DEV ? import('./TwoFactor') : import(/* @vite-ignore */ url));
              setTwoStep(() => mod.TwoFactor);
            }, t('auth.Account.couldnt_open_settings_try_again'))}>{t('auth.Account.two_step_sign_in')}</button>
            <button class="security-link" disabled={busy} onClick={openPreferences}>{t('auth.Account.email_notifications')}</button>
            <label>{t('auth.Account.colours_of_the_editor')}
              <select value={theme} onChange={(e) => {
                const next = e.currentTarget.value as Theme;
                saveTheme(next);
                setTheme(next);
              }}>
                <option value="system">{t('auth.Account.as_on_this_device')}</option>
                <option value="light">{t('auth.Account.light')}</option>
                <option value="dark">{t('auth.Account.dark')}</option>
              </select>
            </label>
          </>}
        {home && can('manageTeam') && <section>
          <h3>{t('auth.Account.invite_a_teammate')}</h3>
          {link ? <>
            <p>{t('auth.Account.share_this_link_privately_it', { role: roleLabel(role).toLowerCase() })}</p>
            <input aria-label={t('auth.Account.invitation_link')} readOnly value={link} onFocus={e => e.currentTarget.select()} onCopy={() => setCopied(true)} />
            <button disabled={busy} onClick={() => run(async () => {
              await navigator.clipboard.writeText(link);
              setCopied(true);
            }, t('auth.Account.select_the_link_above_and'))}>{copied ? t('auth.Account.copied') : t('auth.Account.copy_link')}</button>
          </> : <>
            <label>{t('auth.Account.access')}
              <select value={role} disabled={busy} onChange={e => {
                if (isInviteRole(e.currentTarget.value)) setRole(e.currentTarget.value);
              }}>
                {INVITE_ROLES.map(r => <option key={r.role} value={r.role}>{r.label} · {r.detail}</option>)}
              </select>
            </label>
            {role === 'editor' && <label class="may-design">
              <input type="checkbox" checked={design} disabled={busy} onChange={e => setDesign(e.currentTarget.checked)} /> {designWords.may}
            </label>}
            <button disabled={busy} onClick={() => run(async () => setLink(await createInvite(role, design)),
              t('auth.Account.couldnt_create_an_invitation_try'))}>{t('auth.Account.create_invite_link')}</button>
          </>}
          {location.hostname === 'localhost' && <p>{t('auth.Account.local_site_open_the_link')}</p>}
        </section>}
      </> : !error && <p>{t('auth.Account.loading_account')}</p>}
      {error && <p role="alert">{error}</p>}
    </dialog>
  );
}
