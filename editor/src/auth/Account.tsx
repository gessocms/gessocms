import { useEffect, useRef, useState } from 'preact/hooks';
import { PasswordAccess } from './PasswordAccess';
import { call, Explained } from './api';
import { roleLabel } from './roles';
import type { AccountInfo } from './Devices';
import { useUnsavedInside } from '../ui/unsaved';
import { follow } from '../ui/route';
import { savedTheme, type Theme } from '../ui/theme';
import { saveTheme } from '../ui/themeChoice';
import { can, everywhere } from '../state/role';
import { isRecord } from './webauthn';
import { Problem } from '../ui/loaded';
import { Skeleton } from '../ui/kit';
import { Button, Close } from '../ui/controls';
import { Screen } from '../ui/Screen';
import { t } from '../words';
import { LANGUAGES, type Language } from '../words/languages';
import { LANGUAGE, speak } from '../words/speak';

const UNREAD = LANGUAGES.filter(({ read }) => !read).map(({ name }) => name).join(', ');

function isAccount(data: unknown): data is AccountInfo {
  const item = (v: unknown) => isRecord(v) && typeof v.id === 'string' && typeof v.label === 'string' && typeof v.created === 'number';
  return isRecord(data) && typeof data.name === 'string' && typeof data.displayName === 'string' &&
    typeof data.role === 'string' && Array.isArray(data.keys) && Array.isArray(data.devices) &&
    (data.email === null || data.email === undefined || typeof data.email === 'string') &&
    (data.sso === undefined || (isRecord(data.sso) && typeof data.sso.label === 'string' && typeof data.sso.connected === 'boolean')) &&
    (data.about === undefined || (isRecord(data.about) && [data.about.version, data.about.license, data.about.source].every(v => typeof v === 'string'))) &&
    (data.passwordEnabled === undefined || typeof data.passwordEnabled === 'boolean') &&
    [data.connections, data.stoppedConnections].every(n => n === undefined || typeof n === 'number') &&
    data.keys.every(k => item(k) && (k.used === null || typeof k.used === 'number')) &&
    data.devices.every(d => item(d) && typeof d.current === 'boolean' && typeof d.expires === 'number');
}

/** `inline` shows it as a screen of the workspace, where `close` ends the session. */
export function Account({ close, inline }: { close: () => void; inline?: boolean }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [Panel, setPanel] = useState<typeof import('./Devices').Devices | null>(null);
  const [Preferences, setPreferences] = useState<typeof import('../pages/Preferences').Preferences | null>(null);
  const [view, setView] = useState<'profile' | 'keys'>('profile');
  const [settings, setSettings] = useState(false);
  const [Sessions, setSessions] = useState<typeof import('./Sessions').Sessions | null>(null);
  const [Sso, setSso] = useState<typeof import('./SsoAccount').SsoAccount | null>(null);
  const [TwoStep, setTwoStep] = useState<typeof import('./TwoFactor').TwoFactor | null>(null);
  const [user, setUser] = useState<AccountInfo | null>(null);
  const { mayClose, done } = useUnsavedInside();
  const [theme, setTheme] = useState(savedTheme);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');

  const refresh = async () => {
    setUser(await call('/account', undefined, isAccount));
  };
  useEffect(() => {
    if (!inline) dialog.current?.showModal();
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
  const openSessions = () => run(async () => {
    const url = './sessions.js';
    const [mod] = await Promise.all([
      import.meta.env.DEV ? import('./Sessions') : import(/* @vite-ignore */ url),
      refresh(),
    ]);
    setSessions(() => mod.Sessions);
  }, t('auth.Account.couldnt_open_settings_try_again'));
  const openSso = () => run(async () => {
    const url = './ssoAccount.js';
    const mod = await (import.meta.env.DEV ? import('./SsoAccount') : import(/* @vite-ignore */ url));
    setSso(() => mod.SsoAccount);
  }, t('auth.Account.couldnt_open_settings_try_again'));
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

  const content = <>
      {user ? <>
        <div class="identity">
          <span aria-hidden="true">{Array.from(user.displayName)[0]}</span>
          <p><strong>{user.displayName}</strong><small>{user.roleName ?? roleLabel(user.role)}</small></p>
          {home && <button disabled={busy} onClick={() => open('profile')}>{t('auth.Account.edit_profile')}</button>}
        </div>
        {user.demo && !Preferences && <p>{user.demo}</p>}
        {Panel ? <Panel view={view} user={user} refresh={refresh} back={() => setPanel(null)} /> :
          Sessions ? <Sessions user={user} refresh={refresh} back={() => setSessions(null)} /> :
          Sso ? <Sso back={() => { setSso(null); void run(refresh, t('auth.Account.reopen_your_account_to_refresh')); }} /> :
          Preferences ? <Preferences back={() => setPreferences(null)} /> :
          TwoStep ? <TwoStep back={() => setTwoStep(null)} /> :
          settings ? <>
            <p>{t('auth.Account.account_name')} <strong>{user.name}</strong></p>
            <PasswordAccess mode="settings" back={() => {
              setSettings(false);
              void run(refresh, t('auth.Account.reopen_your_account_to_refresh'));
            }} />
          </> : <>
            {!user.demo && <button class="security-link" disabled={busy} onClick={() => open('keys')}>{t('auth.Account.passkeys')} <span>{user.keys.length} ›</span></button>}
            <button class="security-link" disabled={busy} onClick={openSessions}>{t('auth.Account.devices')} <span>{user.devices.length} ›</span></button>
            {!user.demo && user.sso && <button class="security-link" disabled={busy} onClick={openSso}>{user.sso.label} <span>{user.sso.connected ? t('auth.Account.connected') : t('auth.Account.connect')} ›</span></button>}
            {!user.demo && <button class="security-link" onClick={() => setSettings(true)}>{t('auth.Account.password_and_recovery')} <span aria-hidden="true">›</span></button>}
            {!user.demo && <button class="security-link" disabled={busy} onClick={() => run(async () => {
              const url = './twofactor.js?v=2';
              const mod = await (import.meta.env.DEV ? import('./TwoFactor') : import(/* @vite-ignore */ url));
              setTwoStep(() => mod.TwoFactor);
            }, t('auth.Account.couldnt_open_settings_try_again'))}>{t('auth.Account.two_step_sign_in')} <span aria-hidden="true">›</span></button>}
            {user.connections !== undefined && everywhere() && <a class="security-link" href="?tab=AI%20apps" onClick={inline ? follow : undefined}>{t('pages.settingsTabs.ai_apps')} <span>{user.connections} ›</span></a>}
            {!user.demo && can('edit') && <a class="security-link" href="?tab=AI%20settings" onClick={inline ? follow : undefined}>{t('pages.settingsTabs.ai_settings')} <span aria-hidden="true">›</span></a>}
            <button class="security-link" disabled={busy} onClick={openPreferences}>{t('auth.Account.email_notifications')} <span aria-hidden="true">›</span></button>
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
            <label>{t('auth.Account.language_of_the_editor')}
              <select value={LANGUAGE} aria-describedby="account-language" onChange={(e) => speak(e.currentTarget.value as Language)}>
                {LANGUAGES.map(({ tag, name }) => <option value={tag} lang={tag} key={tag}>{name}</option>)}
              </select>
              <small id="account-language">{t('auth.Account.on_this_browser_not_yet', { UNREAD })}</small>
            </label>
            {user.about && <p><small>{t('auth.Account.gesso_free_software_under_the', { version: user.about.version, license: user.about.license })}{' '}
              <a href={user.about.source} target="_blank" rel="noopener">{t('auth.Account.source_code')}</a></small></p>}
          </>}
      </> : !error && <Skeleton label={t('auth.Account.loading_account')} lines={5} />}
      {error && <Problem retry={user ? undefined : () => void run(refresh, t('auth.Account.couldnt_load_your_account_reload'))}>{error}</Problem>}
  </>;
  if (inline) return (
    <Screen form class="account account--screen" actions={<Button disabled={busy} onClick={close}>{t('pages.entry.sign_out')}</Button>}>{content}</Screen>
  );
  return (
    <dialog class="account" ref={dialog} aria-labelledby="account-title" onClose={() => {
      if (!mayClose()) return dialog.current?.showModal();
      done();
      close();
    }}>
      <header>
        <h2 id="account-title">{t('auth.Account.account_settings')}</h2>
        <Close label={t('auth.Account.close_account')} onClick={() => dialog.current?.close()} />
      </header>
      {content}
    </dialog>
  );
}
