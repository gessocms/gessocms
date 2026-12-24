import { useEffect, useState } from 'preact/hooks';
import { EndConnections } from '../connect/EndConnections';
import type { Has } from '../connect/ending';
import { fieldProblem, useFieldErrors } from '../ui/fieldErrors';
import { SHOWN_ONCE, useUnsaved } from '../ui/unsaved';
import type { Weak } from './api';
import { csrfFromCookie, isRecord } from './webauthn';
import { Problem } from '../ui/loaded';
import { Skeleton } from '../ui/kit';
import { t } from '../words';

interface State extends Has { enabled: boolean; codesLeft: number; required: boolean; password: boolean }
interface Enrolment { secret: string; size: number; path: string }

/** The server's own words: they say what to do. */
async function request(path: string, body?: object): Promise<unknown> {
  const res = await fetch('/api/auth/two-factor' + path, {
    method: body ? 'POST' : 'GET',
    headers: { 'content-type': 'application/json', 'x-csrf-token': csrfFromCookie(document.cookie) },
    body: body && JSON.stringify(body),
  });
  const data: unknown = await res.json().catch(() => null);
  if (res.ok) return data;
  const message = isRecord(data) && typeof data.message === 'string' ? data.message : '';
  if ([401, 429, 503].includes(res.status) && message) throw new Error(message);
  if (res.status !== 409 && res.status !== 422) throw new Error(t('auth.TwoFactor.that_didnt_work_reload_and'));
  throw fieldProblem(refusedField(message), message);
}

/** The server says it in words only. */
export const refusedField = (message: string) =>
  message.startsWith('That password') ? 'current' : message.startsWith('That code') ? 'code' : '';

export function isState(v: unknown): v is State {
  return isRecord(v) && typeof v.enabled === 'boolean' && typeof v.codesLeft === 'number'
    && typeof v.required === 'boolean' && typeof v.password === 'boolean'
    && [v.connections, v.stoppedConnections].every((n) => n === undefined || typeof n === 'number');
}

export function enrolment(v: unknown): Enrolment {
  if (!isRecord(v) || typeof v.secret !== 'string' || !isRecord(v.qr)
    || typeof v.qr.size !== 'number' || typeof v.qr.path !== 'string') throw new Error(t('auth.TwoFactor.unexpected_response_from_the_server'));
  return { secret: v.secret, size: v.qr.size, path: v.qr.path };
}

export function recoveryCodes(v: unknown): string[] {
  const codes = isRecord(v) && Array.isArray(v.recoveryCodes) ? v.recoveryCodes : [];
  if (!codes.length || !codes.every((c) => typeof c === 'string')) throw new Error(t('auth.TwoFactor.unexpected_response_from_the_server'));
  return codes;
}

/** What helps when there is nothing to set up on this page. */
export const elsewhere = ({ signIn, provider }: Weak) =>
  signIn ? t('auth.TwoFactor.you_signed_in_without_one')
    : provider ? t('auth.TwoFactor.you_signed_in_without_one_2')
    : t('auth.TwoFactor.you_signed_in_without_one_3');

/** `abcd efgh …`: easier to type on a phone. */
export const spaced = (secret: string) => secret.replace(/(.{4})(?=.)/g, '$1 ');

/**
 * Turn two-step sign-in on or off. With `done` it is the only thing on the
 * sign-in page, for a role that must have it; with `back` it is a panel of the
 * account dialog. `refused` hears that a password or code was wrong. `ways`
 * says what else helps whoever has to have it.
 */
export function TwoFactor({ back, done, refused, ways }: {
  back?: () => void; done?: () => Promise<void>; refused?: () => void; ways?: Weak;
}) {
  const [state, setState] = useState<State>();
  const [setup, setSetup] = useState<Enrolment>();
  const [codes, setCodes] = useState<string[]>();
  useUnsaved(!!codes, SHOWN_ONCE);
  const Title = done ? 'h1' : 'h2';
  const [change, setChange] = useState<'codes' | 'disable'>();
  const [end, setEnd] = useState(true);
  const [copied, setCopied] = useState(false);
  const [notice, setNotice] = useState('');
  const [error, setError] = useState('');
  const errors = useFieldErrors();
  const [busy, setBusy] = useState(false);

  const load = async () => {
    const data = await request('');
    if (!isState(data)) throw new Error(t('auth.TwoFactor.unexpected_response_from_the_server'));
    setState(data);
  };
  const run = async (action: () => Promise<void>) => {
    if (busy) return;
    setBusy(true);
    errors.clear();
    setNotice('');
    try {
      await action();
    } catch (e) {
      refused?.();
      errors.fail(e);
    } finally {
      setBusy(false);
    }
  };
  const other = ways && !ways.setUp;
  useEffect(() => { if (!other) void run(load); }, []);

  const submit = (e: Event & { currentTarget: HTMLFormElement }) => {
    e.preventDefault();
    const form = new FormData(e.currentTarget);
    const text = (name: string) => String(form.get(name) ?? '');
    void run(async () => {
      if (setup) {
        setCodes(recoveryCodes(await request('/enable', { code: text('code'), endConnections: end })));
        setSetup(undefined);
      } else if (change) {
        const data = await request('/' + change, { currentPassword: text('current'), code: text('code') });
        if (change === 'codes') setCodes(recoveryCodes(data));
        else {
          setNotice(t('auth.TwoFactor.two_step_sign_in_is'));
          await load();
        }
        setChange(undefined);
      } else {
        setSetup(enrolment(await request('/begin', { currentPassword: text('current') })));
      }
    });
  };
  const cancel = setup || change
    ? () => { setSetup(undefined); setChange(undefined); errors.clear(); }
    : back;

  const codeField = (hint: string) => <label>{hint}
    <input name="code" required autoComplete="one-time-code" autoCapitalize="none" spellcheck={false} maxLength={64}
      {...errors.at('code')} />
    {errors.note('code')}
  </label>;
  const passwordField = <label>{t('auth.TwoFactor.current_password')}
    <input name="current" type="password" required autoComplete="current-password" {...errors.at('current')} />
    {errors.note('current')}
  </label>;

  if (other) return <div class="credentials">
    <Title>{t('auth.TwoFactor.your_role_needs_a_second')}</Title>
    <p>{elsewhere(ways)}</p>
  </div>;
  if (codes) return <div class="credentials">
    <Title>{t('auth.TwoFactor.save_your_recovery_codes')}</Title>
    <p>{t('auth.TwoFactor.each_code_signs_you_in')}</p>
    <ul class="recovery-codes" aria-label={t('auth.TwoFactor.recovery_codes')}>{codes.map((c) => <li key={c}><code>{c}</code></li>)}</ul>
    <button type="button" onClick={async () => {
      try {
        await navigator.clipboard.writeText(codes.join('\n'));
        setCopied(true);
        setError('');
      } catch { setError(t('auth.TwoFactor.select_and_copy_the_codes')); }
    }}>{copied ? t('auth.TwoFactor.copied') : t('auth.TwoFactor.copy_codes')}</button>
    {error && <Problem>{error}</Problem>}
    {errors.rest()}
    <button type="button" class="secondary" disabled={busy} onClick={() => void run(async () => {
      if (done) return done();
      await load();
      setCodes(undefined);
      setCopied(false);
    })}>{t('auth.TwoFactor.ive_saved_my_codes')}</button>
  </div>;

  return <form key={setup ? 'setup' : change} class="credentials" onSubmit={submit}>
    <Title>{change === 'codes' ? t('auth.TwoFactor.new_recovery_codes') : change ? t('auth.TwoFactor.turn_off_two_step_sign') : t('auth.TwoFactor.two_step_sign_in')}</Title>
    {setup ? <>
      <p>{t('auth.TwoFactor.scan_this_with_an_authenticator')}</p>
      <svg class="qr" role="img" aria-label={t('auth.TwoFactor.qr_code_for_your_authenticator')} shape-rendering="crispEdges"
        viewBox={`-4 -4 ${setup.size + 8} ${setup.size + 8}`}><path d={setup.path} /></svg>
      <details><summary>{t('auth.TwoFactor.cant_scan_it')}</summary>
        <p>{t('auth.TwoFactor.add_an_account_by_hand')} <code>{spaced(setup.secret)}</code></p>
      </details>
      {codeField(t('auth.TwoFactor.code_from_the_app'))}
      <p>{t('auth.TwoFactor.turning_it_on_signs_out')}</p>
      <EndConnections turningOn has={state ?? {}} end={end} change={setEnd} disabled={busy} />
    </> : change ? <>
      <p>{change === 'codes' ? t('auth.TwoFactor.the_codes_you_have_now') : t('auth.TwoFactor.your_password_alone_will_sign')}</p>
      {passwordField}
      {codeField(t('auth.TwoFactor.code_from_the_app_or'))}
    </> : state?.enabled ? <>
      <p>{t('auth.TwoFactor.on_signing_in_with_your')}</p>
      <p>{state.codesLeft === 1 ? t('auth.TwoFactor.1_recovery_code') : state.codesLeft + t('auth.TwoFactor.recovery_codes_2')} {t('auth.TwoFactor.left')}</p>
    </> : state?.password ? <>
      <p>{done ? t('auth.TwoFactor.this_site_asks_your_role_2')
        : t('auth.TwoFactor.protect_your_account_even_if')}</p>
      {ways?.signIn && <p>{t('auth.TwoFactor.you_can_also_sign_out')}</p>}
      {passwordField}
    </> : state && <p>{t('auth.TwoFactor.you_sign_in_with_a')}</p>}
    {errors.rest()}
    {notice && <p role="status">{notice}</p>}
    {!state && busy && <Skeleton label={t('auth.TwoFactor.loading')} />}
    {state?.enabled && !change ? <>
      <button type="button" onClick={() => { setNotice(''); setChange('codes'); }}>{t('auth.TwoFactor.get_new_recovery_codes')}</button>
      {!state.required && <button type="button" class="secondary" onClick={() => setChange('disable')}>{t('auth.TwoFactor.turn_off')}</button>}
      {state.required && <p>{t('auth.TwoFactor.your_role_requires_it_so')}</p>}
    </> : state?.password && <button type="submit" disabled={busy}>
      {busy ? t('auth.TwoFactor.please_wait') : setup ? t('auth.TwoFactor.turn_on') : change === 'codes' ? t('auth.TwoFactor.get_new_codes') : change ? t('auth.TwoFactor.turn_off') : t('auth.TwoFactor.continue')}
    </button>}
    {cancel && <button type="button" class="secondary" disabled={busy} onClick={cancel}>{setup || change ? t('auth.TwoFactor.cancel') : t('auth.TwoFactor.back_to_account')}</button>}
  </form>;
}
