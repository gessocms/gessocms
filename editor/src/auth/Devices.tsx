import { useState } from 'preact/hooks';
import { fieldProblem, useFieldErrors } from '../ui/fieldErrors';
import { useUnsaved } from '../ui/unsaved';
import { assertion, call, completeRegistration, enrollPasskey, logoutOthers, Explained, removeLastPasskey } from './api';
import { t } from '../words';

interface Item { id: string; label: string; created: number }
export interface AccountInfo {
  displayName: string;
  name: string;
  email?: string | null;
  role: string;
  passwordEnabled?: boolean;
  keys: (Item & { used: number | null })[];
  devices: (Item & { expires: number; current: boolean })[];
}

interface Props {
  view: 'profile' | 'keys' | 'devices';
  user: AccountInfo;
  refresh: () => Promise<void>;
  back: () => void;
}

const date = (ms: number) => new Date(ms).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });

export function Devices({ view, user, refresh, back }: Props) {
  const [name, setName] = useState(view === 'profile' ? user.displayName : '');
  const [editing, setEditing] = useState<string | null>(null);
  const [currentPassword, setCurrentPassword] = useState('');
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState('');
  const [error, setError] = useState('');
  const saved = view === 'profile' ? user.displayName : user.keys.find(k => k.id === editing)?.label ?? '';
  const errors = useFieldErrors();
  const { mayClose } = useUnsaved((view === 'profile' || editing !== null) && name.trim() !== saved);
  const run = async (action: () => Promise<unknown>, message: string) => {
    if (busy) return;
    setBusy(true);
    setNotice('');
    setError('');
    errors.clear();
    try {
      await action();
      setEditing(null);
      setNotice(message);
      try { await refresh(); } catch { setError(t('auth.Devices.reopen_your_account_to_refresh')); }
    } catch (e) {
      if (e instanceof Explained) setError(e.message);
      else if (e instanceof DOMException && e.name === 'InvalidStateError') setError(t('auth.Devices.this_provider_already_has_a'));
      else if (e instanceof DOMException && e.name === 'NotAllowedError') setError(t('auth.Devices.passkey_request_canceled_or_timed'));
      else if (e instanceof Error && e.message === '429') setError(t('auth.Devices.too_many_attempts_wait_a'));
      else if (e instanceof Error && /^(400|422)$/.test(e.message) && (profile || editing !== null)) {
        errors.fail(fieldProblem('name', t('auth.Devices.use_a_name_of_up')));
      } else if (e instanceof Error && e.message === '401') {
        errors.fail(editing === '' && !user.keys.length ? fieldProblem('current', t('auth.Devices.that_password_is_not_correct'))
          : Error(view === 'keys' ? t('auth.Devices.that_passkey_could_not_confirm') : t('auth.Devices.sign_in_again_to_continue')));
      } else setError(t('auth.Devices.couldnt_save_the_change_check'));
    } finally {
      setBusy(false);
    }
  };

  const changeKey = async (id: string) => {
    if (!id && user.keys.length === 0) {
      await enrollPasskey(name.trim(), currentPassword);
      return;
    }
    if (id && user.keys.length === 1 && user.passwordEnabled) {
      await removeLastPasskey(id);
      return;
    }
    const proof = await assertion('/keys/verify', { id });
    const result = await call('/keys/change', { assertion: proof, id, name: id ? '' : name.trim() });
    if (!id) await completeRegistration(result, 'keys');
  };

  const profile = view === 'profile';
  const save = () => {
    if (!name.trim()) return;
    if (profile) void run(() => call('/account', { name: name.trim() }), t('auth.Devices.profile_saved'));
    else if (editing) void run(() => call('/keys/rename', { id: editing, name: name.trim() }), t('auth.Devices.passkey_renamed'));
    else void run(() => changeKey(''), t('auth.Devices.passkey_added'));
  };

  return (
    <section class="access-panel">
      <h3>{{ profile: t('auth.Devices.edit_profile'), keys: t('auth.Devices.passkeys'), devices: t('auth.Devices.devices') }[view]}</h3>
      {profile && <p>{t('auth.Devices.you_sign_in_as_your', { strong: <strong>{user.email || user.name}</strong> })}</p>}
      {view === 'keys' && editing === null && <>
        <p>{user.keys.length === 0
          ? t('auth.Devices.passkeys_are_optional_add_one')
          : t('auth.Devices.keep_a_second_passkey_on')}</p>
        {user.keys.map(k => (
          <div class="access-row" key={k.id}>
            <strong>{k.label}</strong>
            <small>{k.used ? t('auth.Devices.last_used') + date(k.used) : t('auth.Devices.added') + date(k.created)}</small>
            <div>
              <button disabled={busy} onClick={() => { setName(k.label); setEditing(k.id); setNotice(''); }}>{t('auth.Devices.rename')}</button>
              {(user.keys.length > 1 || user.passwordEnabled) && <button class="danger" disabled={busy} onClick={() => {
                const last = user.keys.length === 1;
                const msg = last
                  ? t('auth.Devices.remove') + k.label + t('auth.Devices.you_will_still_sign_in')
                  : t('auth.Devices.remove') + k.label + t('auth.Devices.and_sign_out_other_sessions');
                if (confirm(msg)) {
                  void run(() => changeKey(k.id), t('auth.Devices.passkey_removed_other_sessions_signed'));
                }
              }}>{t('auth.Devices.remove_2')}</button>}
            </div>
          </div>
        ))}
        {user.keys.length < 10 && <button disabled={busy} onClick={() => {
          setName(''); setEditing(''); setNotice(''); setError('');
        }}>{t('auth.Devices.add_passkey')}</button>}
      </>}
      {(profile || editing !== null) && (
        <form onSubmit={e => { e.preventDefault(); save(); }}>
          <label>{profile ? t('auth.Devices.display_name') : t('auth.Devices.passkey_name')}
            <input required maxLength={64} value={name} disabled={busy} placeholder={profile ? '' : t('auth.Devices.eg_travel_key')}
              onInput={e => { setName(e.currentTarget.value); setNotice(''); errors.clear(); }} {...errors.at('name')} />
          </label>
          {errors.note('name')}
          {editing === '' && user.keys.length === 0 && (
            <>
              <p>{t('auth.Devices.confirm_your_current_password_then')}</p>
              <label>{t('auth.Devices.current_password')}
                <input type="password" required autoComplete="current-password" value={currentPassword}
                  disabled={busy} onInput={e => { setCurrentPassword(e.currentTarget.value); errors.clear(); }} {...errors.at('current')} />
              </label>
              {errors.note('current')}
            </>
          )}
          {editing === '' && user.keys.length > 0 && <p>{t('auth.Devices.first_verify_with_an_existing')}</p>}
          <button disabled={busy || !name.trim() || (editing === '' && user.keys.length === 0 && !currentPassword)}
            type="submit">{busy ? t('auth.Devices.please_wait') : editing === '' ? (user.keys.length === 0 ? t('auth.Devices.add_passkey') : t('auth.Devices.verify_and_add_passkey')) : t('auth.Devices.save_changes')}</button>
        </form>
      )}
      {view === 'devices' && <>
        <p>{t('auth.Devices.each_sign_in_creates_a')}</p>
        {user.devices.map(d => (
          <div class="access-row" key={d.id}>
            <strong>{d.label}</strong>
            {d.current && <em>{t('auth.Devices.this_session')}</em>}
            <small>{t('auth.Devices.signed_in_expires', { created: date(d.created), br: <br />, expires: date(d.expires) })}</small>
            {!d.current && <div><button class="danger" disabled={busy} onClick={() => {
              if (confirm(t('auth.Devices.sign_out_this_session_on') + d.label + '?')) {
                void run(() => call('/devices/revoke', { id: d.id }), t('auth.Devices.session_signed_out'));
              }
            }}>{t('auth.Devices.sign_out_session')}</button></div>}
          </div>
        ))}
        {user.devices.length > 1 && <button disabled={busy} onClick={() => {
          if (confirm(t('auth.Devices.sign_out_every_other_session'))) void run(logoutOthers, t('auth.Devices.other_sessions_signed_out'));
        }}>{t('auth.Devices.sign_out_other_sessions')}</button>}
      </>}
      {notice && <p role="status">{notice}</p>}
      {error && <p role="alert">{error}</p>}
      {errors.rest()}
      <button class="secondary" disabled={busy} onClick={() => {
        if (!mayClose()) return;
        if (editing === null) back();
        else { setEditing(null); setCurrentPassword(''); setError(''); errors.clear(); }
      }}>{editing === null ? t('auth.Devices.back_to_account') : t('auth.Devices.cancel')}</button>
    </section>
  );
}
