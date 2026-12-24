import { useEffect, useState } from 'preact/hooks';
import { EndConnections } from '../connect/EndConnections';
import type { Has } from '../connect/ending';
import { fieldProblem, useFieldErrors } from '../ui/fieldErrors';
import { SHOWN_ONCE, useUnsaved } from '../ui/unsaved';
import type { Weak } from './api';
import { csrfFromCookie, isRecord } from './webauthn';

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
  if (res.status !== 409 && res.status !== 422) throw new Error('That didn’t work. Reload and try again.');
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
    || typeof v.qr.size !== 'number' || typeof v.qr.path !== 'string') throw new Error('Unexpected response from the server.');
  return { secret: v.secret, size: v.qr.size, path: v.qr.path };
}

export function recoveryCodes(v: unknown): string[] {
  const codes = isRecord(v) && Array.isArray(v.recoveryCodes) ? v.recoveryCodes : [];
  if (!codes.length || !codes.every((c) => typeof c === 'string')) throw new Error('Unexpected response from the server.');
  return codes;
}

/** What helps when there is nothing to set up on this page. */
export const elsewhere = ({ signIn, provider }: Weak) =>
  signIn ? 'You signed in without one. Sign out, then sign in with your passkey, or with your password and a code from your authenticator app.'
    : provider ? 'You signed in without one.'
    : 'You signed in without one, and this account has no way to add it. Ask an owner of this site for a reset link.';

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
    if (!isState(data)) throw new Error('Unexpected response from the server.');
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
          setNotice('Two-step sign-in is off.');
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
  const passwordField = <label>Current password
    <input name="current" type="password" required autoComplete="current-password" {...errors.at('current')} />
    {errors.note('current')}
  </label>;

  if (other) return <div class="credentials">
    <Title>Your role needs a second step</Title>
    <p>{elsewhere(ways)}</p>
  </div>;
  if (codes) return <div class="credentials">
    <Title>Save your recovery codes</Title>
    <p>Each code signs you in once if you lose your phone. Keep them somewhere other than your phone. They won’t appear again.</p>
    <ul class="recovery-codes" aria-label="Recovery codes">{codes.map((c) => <li key={c}><code>{c}</code></li>)}</ul>
    <button type="button" onClick={async () => {
      try {
        await navigator.clipboard.writeText(codes.join('\n'));
        setCopied(true);
        setError('');
      } catch { setError('Select and copy the codes manually.'); }
    }}>{copied ? 'Copied' : 'Copy codes'}</button>
    {error && <p role="alert">{error}</p>}
    {errors.rest()}
    <button type="button" class="secondary" disabled={busy} onClick={() => void run(async () => {
      if (done) return done();
      await load();
      setCodes(undefined);
      setCopied(false);
    })}>I’ve saved my codes</button>
  </div>;

  return <form key={setup ? 'setup' : change} class="credentials" onSubmit={submit}>
    <Title>{change === 'codes' ? 'New recovery codes' : change ? 'Turn off two-step sign-in' : 'Two-step sign-in'}</Title>
    {setup ? <>
      <p>Scan this with an authenticator app, then enter the six digits it shows.</p>
      <svg class="qr" role="img" aria-label="QR code for your authenticator app" shape-rendering="crispEdges"
        viewBox={`-4 -4 ${setup.size + 8} ${setup.size + 8}`}><path d={setup.path} /></svg>
      <details><summary>Can’t scan it?</summary>
        <p>Add an account by hand with this key: <code>{spaced(setup.secret)}</code></p>
      </details>
      {codeField('Code from the app')}
      <p>Turning it on signs out your other sessions.</p>
      <EndConnections turningOn has={state ?? {}} end={end} change={setEnd} disabled={busy} />
    </> : change ? <>
      <p>{change === 'codes' ? 'The codes you have now stop working.' : 'Your password alone will sign you in again.'}</p>
      {passwordField}
      {codeField('Code from the app, or a recovery code')}
    </> : state?.enabled ? <>
      <p>On. Signing in with your password also needs a code from your authenticator app.</p>
      <p>{state.codesLeft === 1 ? '1 recovery code' : state.codesLeft + ' recovery codes'} left.</p>
    </> : state?.password ? <>
      <p>{done ? 'This site asks your role for a second step. After your password, you enter a code from an app on your phone. You only set this up once.'
        : 'Protect your account even if someone learns your password. You enter a code from an app on your phone after your password.'}</p>
      {ways?.signIn && <p>You can also sign out, and sign in with your passkey instead.</p>}
      {passwordField}
    </> : state && <p>You sign in with a passkey, which already needs your device and your fingerprint, face or PIN. There is nothing to add.</p>}
    {errors.rest()}
    {notice && <p role="status">{notice}</p>}
    {!state && busy && <p role="status">Loading…</p>}
    {state?.enabled && !change ? <>
      <button type="button" onClick={() => { setNotice(''); setChange('codes'); }}>Get new recovery codes</button>
      {!state.required && <button type="button" class="secondary" onClick={() => setChange('disable')}>Turn off</button>}
      {state.required && <p>Your role requires it, so it can’t be turned off.</p>}
    </> : state?.password && <button type="submit" disabled={busy}>
      {busy ? 'Please wait…' : setup ? 'Turn on' : change === 'codes' ? 'Get new codes' : change ? 'Turn off' : 'Continue'}
    </button>}
    {cancel && <button type="button" class="secondary" disabled={busy} onClick={cancel}>{setup || change ? 'Cancel' : 'Back to account'}</button>}
  </form>;
}
