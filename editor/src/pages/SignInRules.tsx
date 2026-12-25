import { useEffect, useState } from 'preact/hooks';
import { assertion } from '../auth/api';
import { roleLabel } from '../auth/roles';
import { messageFrom, Refused, send } from '../auth/send';
import { SSO } from '../auth/ssoWords';
import { isRecord } from '../auth/webauthn';
import { Button, Close, Dialog, Input, Select } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { Skeleton } from '../ui/kit';
import { LoadError, Problem } from '../ui/loaded';
import { shortDay } from '../ui/time';
import { differs, useUnsaved } from '../ui/unsaved';
import { asksWhere, choices as rolesToGive, givesOf, loadOwnRoles, loadRoles, type Gives, type Place, type Roles } from './roleChoice';
import { duration, LIMITS, SETUP } from './signInRulesWords';
import { t } from '../words';
import './signInRules.css';

interface Group extends Gives { group: string }
export interface Rules {
  scopes: string;
  groupsClaim: string;
  groups: Group[];
  create: boolean;
  newcomerRole: string | null;
  newcomerRoleId?: string;
  newcomerPlaces?: Place[];
  domains: string[];
  matchEmail: boolean;
  secondStep: boolean;
  askAgainHours: number;
}
interface Provider {
  label: string; issuer: string; clientId: string; hasSecret: boolean; rules: Rules;
  proven: boolean; required: boolean; connected: number; byGroup: number;
}
interface Owner { id: string; name: string; local: boolean; exempt: boolean; connected: boolean }
interface Tie { name: string; how: keyof typeof SETUP.tie }
interface Removed { id: string; name: string; email: string | null; at: number; ties: Tie[] }
interface Setup { provider: Provider | null; owners: Owner[]; removed: Removed[]; redirectUri: string }

const isSetup = (v: unknown): v is Setup =>
  isRecord(v) && Array.isArray(v.owners) && Array.isArray(v.removed) && typeof v.redirectUri === 'string' && (v.provider === null || isRecord(v.provider));

async function setup(method: 'GET' | 'PUT' | 'DELETE', path = '/sso', body?: object): Promise<Setup> {
  const data: unknown = await send(path, method, SSO.failed, body);
  if (!isSetup(data)) throw new Refused(SSO.failed, 0, '');
  return data;
}

const letIn = (r: Removed) => {
  const others = r.ties.filter((t) => t.how === 'removed').map((t) => t.name);
  return others.length ? SETUP.letInBut(r.name, others.join(', ')) : SETUP.letInDone(r.name);
};

/** The choices, with the stored value among them whatever it is. */
export const choices = (usual: number[], now: number, most = Infinity) =>
  [...new Set([...usual, now])].filter((n) => n <= most || n === now).sort((a, b) => a - b);

const IDLE = [30, 60, 240, 720, 1440, 4320, 10080, 43200];
const LONGEST = [720, 1440, 10080, 20160, 43200, 129600];
const ASK_AGAIN = [1, 4, 12, 24, 72, 168];

function Limits() {
  const [saved, setSaved] = useState<{ idle: number; longest: number }>();
  const [idle, setIdle] = useState(0);
  const [longest, setLongest] = useState(0);
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState('');
  const [error, setError] = useState('');
  useUnsaved(!!saved && (saved.idle !== idle || saved.longest !== longest));
  const run = async (body?: object) => {
    setBusy(true);
    setNotice('');
    setError('');
    try {
      const data = await send('/sessions/policy', body ? 'PUT' : 'GET', SSO.failed, body);
      const now = { idle: Number(data.idleMinutes), longest: Number(data.longestMinutes) };
      setSaved(now);
      setIdle(now.idle);
      setLongest(now.longest);
      if (body) setNotice(LIMITS.saved);
    } catch (e) {
      setError(messageFrom(e, SSO.failed));
    } finally {
      setBusy(false);
    }
  };
  useEffect(() => void run(), []);
  const pick = (label: string, value: number, options: number[], set: (n: number) => void) => <label class="rule-field">
    <span>{label}</span>
    <Select value={String(value)} disabled={busy} onChange={(e) => { set(Number(e.currentTarget.value)); setNotice(''); }}>
      {options.map((n) => <option key={n} value={n}>{duration(n)}</option>)}
    </Select>
  </label>;
  return <fieldset class="access-policy">
    <legend>{LIMITS.title}</legend>
    <p>{LIMITS.intro}</p>
    {saved ? <form class="rule-row" onSubmit={(e) => {
      e.preventDefault();
      void run({ idleMinutes: idle, longestMinutes: longest });
    }}>
      {pick(LIMITS.idle, idle, choices(IDLE, idle, longest), setIdle)}
      {pick(LIMITS.longest, longest, choices(LONGEST, longest), (n) => { setLongest(n); if (idle > n) setIdle(n); })}
      <Button type="submit" disabled={busy || (saved.idle === idle && saved.longest === longest)}>{LIMITS.save}</Button>
    </form> : error ? <LoadError retry={() => void run()}>{SSO.loadFailed}</LoadError> : <Skeleton label={SSO.loading} lines={2} />}
    {notice && <p role="status">{notice}</p>}
    {saved && error && <Problem>{error}</Problem>}
  </fieldset>;
}

const EMPTY: Rules = {
  scopes: '', groupsClaim: 'groups', groups: [], create: false, newcomerRole: 'viewer', domains: [], matchEmail: false, secondStep: false,
  askAgainHours: 12,
};

/** With the first group, new people come in by their group only. An owner can choose otherwise after that. */
export const withGroup = (rules: Rules): Pick<Rules, 'groups' | 'newcomerRole'> =>
  ({ groups: [...rules.groups, { group: '', role: 'viewer' }], newcomerRole: rules.groups.length ? rules.newcomerRole : null });

/** What happens to somebody who is in no group of the list. */
export const withoutGroup = ({ create, newcomerRole, newcomerRoleId }: Rules, all?: Roles) =>
  create && newcomerRole ? SETUP.othersComeIn(all?.roles.find(({ id }) => id === newcomerRoleId)?.name ?? roleLabel(newcomerRole)) : SETUP.othersStayOut;

/** Where people work whose role leaves it to them. Without it they would see nothing but what visitors see. */
function Where({ role, places, who, change, all, busy }: { role: string; places?: Place[]; who: string; change: (places: Place[]) => void; all?: Roles; busy: boolean }) {
  const [asking, ask] = useState<{ Dialog: (typeof import('./OwnRoles'))['PlacesDialog'] }>();
  if (!asksWhere(role, all)) return null;
  const title = who ? t('pages.SignInRules.where_of', { group: who }) : t('pages.SignInRules.where');
  return <>
    <Button disabled={busy} aria-label={title} onClick={() => void loadOwnRoles().then((m) => ask({ Dialog: m.PlacesDialog }))}>
      {places?.length ? t('pages.Team.works_on', { count: places.length }) : t('pages.SignInRules.not_chosen')}</Button>
    {asking && <asking.Dialog title={title} places={places ?? []} save={change} close={() => ask(undefined)} />}
  </>;
}

function ProviderForm({ state, saved, cancel }: { state: Setup; saved: (s: Setup) => void; cancel: () => void }) {
  const old = state.provider;
  const [start] = useState(() => ({
    label: old?.label ?? '', issuer: old?.issuer ?? '', clientId: old?.clientId ?? '', clientSecret: '',
    domains: old?.rules.domains.join(' ') ?? '', rules: old?.rules ?? EMPTY,
  }));
  const [draft, setDraft] = useState(start);
  const [busy, setBusy] = useState(false);
  const [copied, setCopied] = useState(false);
  const [roles, setRoles] = useState<Roles>();
  useEffect(() => void loadRoles().then(setRoles, () => {}), []);
  const errors = useFieldErrors();
  const { mayClose, done } = useUnsaved(differs(draft, start));
  const set = (change: Partial<typeof start>) => { setDraft({ ...draft, ...change }); errors.clear(); };
  const rule = (change: Partial<Rules>) => set({ rules: { ...draft.rules, ...change } });
  const group = (at: number, change: Partial<Group>) =>
    rule({ groups: draft.rules.groups.map((g, n) => (n === at ? { ...g, ...change } : g)) });

  const save = async () => {
    setBusy(true);
    errors.clear();
    try {
      const { domains, clientSecret, rules, ...rest } = draft;
      // Nothing typed keeps the stored secret. Without one it is a client that has none.
      const secret = clientSecret || old?.hasSecret ? { clientSecret: clientSecret || undefined } : { clientSecret: '' };
      const next = await setup('PUT', '/sso', { ...rest, ...secret, rules: { ...rules, domains: domains.split(/[\s,;]+/).filter(Boolean) } });
      done();
      saved(next);
    } catch (e) {
      errors.fail(e);
    } finally {
      setBusy(false);
    }
  };

  const text = (field: 'label' | 'issuer' | 'clientId' | 'clientSecret' | 'domains', label: string, hint: string, extra: object = {}) =>
    <label class="rule-field wide"><span>{label}</span>
      <Input value={draft[field]} disabled={busy} autoComplete="off" spellcheck={false}
        onInput={(e) => set({ [field]: e.currentTarget.value })} {...extra} {...errors.at(field, hint ? `hint-${field}` : undefined)} />
      {hint && <small id={`hint-${field}`}>{hint}</small>}
      {errors.note(field)}
    </label>;
  const check = (field: 'create' | 'matchEmail' | 'secondStep', label: string, hint: string) =>
    <label class="access-choice"><input type="checkbox" checked={draft.rules[field]} disabled={busy}
      aria-describedby={`hint-${field}`} onChange={(e) => rule({ [field]: e.currentTarget.checked })} />
      <span>{label}<small id={`hint-${field}`}>{hint}</small></span></label>;
  const byGroup = draft.rules.groups.length > 0;

  return <form class="rule-form" onSubmit={(e) => { e.preventDefault(); void save(); }}>
    <div class="rule-field wide"><span id="redirect-label">{SETUP.redirect}</span>
      <span class="rule-row">
        <Input readOnly aria-labelledby="redirect-label" aria-describedby="redirect-hint" value={state.redirectUri} onFocus={(e) => e.currentTarget.select()} />
        <Button onClick={() => void navigator.clipboard.writeText(state.redirectUri).then(() => setCopied(true), () => {})}>{copied ? SETUP.copied : SETUP.copy}</Button>
      </span>
      <small id="redirect-hint">{SETUP.redirectHint}</small>
    </div>
    {text('label', SETUP.label, SETUP.labelHint, { required: true, maxLength: 40 })}
    {text('issuer', SETUP.issuer, SETUP.issuerHint, { required: true, type: 'url' })}
    {text('clientId', SETUP.clientId, '', { required: true })}
    {text('clientSecret', SETUP.clientSecret, old?.hasSecret ? SETUP.secretKept : SETUP.secretHint, { type: 'password', autoComplete: 'new-password' })}
    <fieldset>
      <legend>{SETUP.people}</legend>
      {check('create', SETUP.create, SETUP.createHint)}
      {draft.rules.create && <label class="rule-field"><span>{SETUP.newcomerRole}</span>
        <Select value={draft.rules.newcomerRoleId ?? draft.rules.newcomerRole ?? ''} disabled={busy} {...errors.at('newcomerRole')}
          onChange={(e) => {
            const { role, roleId } = givesOf(e.currentTarget.value, roles);
            rule({ newcomerRole: role || null, newcomerRoleId: roleId, newcomerPlaces: undefined });
          }}>
          {(byGroup || !draft.rules.newcomerRole) && <option value="">{SETUP.byGroupOnly}</option>}
          {rolesToGive(roles, { with: draft.rules.newcomerRoleId }).map((r) => <option key={r.value} value={r.value}>{r.label}</option>)}
        </Select>
        {errors.note('newcomerRole')}
      </label>}
      {draft.rules.create && <Where role={draft.rules.newcomerRoleId ?? ''} places={draft.rules.newcomerPlaces} who="" all={roles} busy={busy}
        change={(newcomerPlaces) => rule({ newcomerPlaces })} />}
      {check('matchEmail', SETUP.matchEmail, SETUP.matchHint)}
      {text('domains', SETUP.domains, SETUP.domainsHint)}
      {check('secondStep', SETUP.secondStep, SETUP.secondHint)}
      <label class="rule-field"><span>{SETUP.askAgain}</span>
        <Select value={String(draft.rules.askAgainHours)} disabled={busy} {...errors.at('askAgainHours', 'hint-again')}
          onChange={(e) => rule({ askAgainHours: Number(e.currentTarget.value) })}>
          {choices(ASK_AGAIN, draft.rules.askAgainHours || 12).map((n) => <option key={n} value={n}>{duration(n * 60)}</option>)}
          <option value="0">{SETUP.askNever}</option>
        </Select>
        <small id="hint-again">{SETUP.askAgainHint}</small>
        {errors.note('askAgainHours')}
      </label>
    </fieldset>
    <fieldset>
      <legend>{SETUP.groups}</legend>
      <p>{SETUP.groupsHint}{byGroup && ' ' + withoutGroup(draft.rules, roles)}</p>
      {draft.rules.groups.map((g, n) => <div class="rule-row" key={n}>
        <Input aria-label={SETUP.group} value={g.group} disabled={busy} required {...errors.at('groups')}
          onInput={(e) => group(n, { group: e.currentTarget.value })} />
        <Select aria-label={SETUP.role} value={g.roleId ?? g.role} disabled={busy}
          onChange={(e) => group(n, { roleId: undefined, places: undefined, ...givesOf(e.currentTarget.value, roles) })}>
          {rolesToGive(roles, { owner: true, with: g.roleId ?? g.role }).map((r) => <option key={r.value} value={r.value}>{r.label}</option>)}
        </Select>
        <Where role={g.roleId ?? ''} places={g.places} who={g.group} all={roles} busy={busy} change={(places) => group(n, { places })} />
        <Close label={SETUP.removeGroup(g.group)} disabled={busy}
          onClick={() => rule({ groups: draft.rules.groups.filter((_, at) => at !== n) })} />
      </div>)}
      {errors.note('groups')}
      {!byGroup && !!old?.rules.groups.length && !!old.byGroup && <p aria-live="polite"><strong>{SETUP.noGroups(old.byGroup)}</strong></p>}
      <div class="rule-row"><Button disabled={busy} onClick={() => rule(withGroup(draft.rules))}>{SETUP.addGroup}</Button></div>
      <details>
        <summary>{SETUP.advanced}</summary>
        {([['groupsClaim', SETUP.groupsClaim, SETUP.claimHint], ['scopes', SETUP.scopes, SETUP.scopesHint]] as const).map(([field, label, hint]) =>
          <label class="rule-field wide" key={field}><span>{label}</span>
            <Input value={draft.rules[field]} disabled={busy} onInput={(e) => rule({ [field]: e.currentTarget.value })} {...errors.at(field, `hint-${field}`)} />
            <small id={`hint-${field}`}>{hint}</small>
            {errors.note(field)}
          </label>)}
      </details>
    </fieldset>
    {errors.rest()}
    <div class="rule-row">
      <Button type="submit" variant="primary" disabled={busy}>{busy ? SETUP.checking : SETUP.save}</Button>
      <Button disabled={busy} onClick={() => { if (mayClose()) cancel(); }}>{SETUP.cancel}</Button>
    </div>
  </form>;
}

function Requirement({ provider, owners, me, busy, change }: {
  provider: Provider; owners: Owner[]; me: string; busy: boolean; change: (required: boolean, exempt: string[]) => void;
}) {
  const it = provider.label;
  const [chosen, setChosen] = useState(() => owners.filter((o) => o.local && (provider.required ? o.exempt : o.id === me)).map((o) => o.id));
  const [ask, setAsk] = useState(false);
  const list = <>
    {owners.map((o) => <label class="access-choice" key={o.id}>
      <input type="checkbox" checked={chosen.includes(o.id)} disabled={busy || !o.local} onChange={(e) =>
        setChosen(e.currentTarget.checked ? [...chosen, o.id] : chosen.filter((id) => id !== o.id))} />
      <span>{o.name}{!o.local && ` · ${SETUP.noLocal}`}</span>
    </label>)}
    {!chosen.length && <p>{SETUP.requireNobody}</p>}
  </>;
  return <div class="rule-form">
    <h3>{SETUP.requireTitle(it)}</h3>
    {!provider.proven ? <p>{SETUP.requireFirst(it)}</p> : <>
      <p>{provider.required ? SETUP.required(it) : SETUP.requireIntro}</p>
      {list}
      <div class="rule-row">
        <Button disabled={busy || !chosen.length} onClick={() => (provider.required ? change(true, chosen) : setAsk(true))}>
          {provider.required ? SETUP.changeOwners : SETUP.require(it)}</Button>
        {provider.required && <Button disabled={busy} onClick={() => change(false, [])}>{SETUP.stop}</Button>}
      </div>
    </>}
    {ask && <Dialog title={SETUP.require(it)} onDismiss={() => setAsk(false)}>
      <p>{SETUP.requireConfirm}</p>
      <div class="confirm-actions">
        <Button onClick={() => setAsk(false)}>{SETUP.cancel}</Button>
        <Button variant="primary" onClick={() => { setAsk(false); change(true, chosen); }}>{SETUP.require(it)}</Button>
      </div>
    </Dialog>}
  </div>;
}

function IdentityProvider({ me }: { me: string }) {
  const [state, setState] = useState<Setup>();
  const [editing, setEditing] = useState(false);
  const [removing, setRemoving] = useState(false);
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState('');
  const [error, setError] = useState('');
  const run = async (action: () => Promise<Setup>, message = '') => {
    setBusy(true);
    setNotice('');
    setError('');
    try {
      setState(await action());
      setNotice(message);
    } catch (e) {
      setError(messageFrom(e, SSO.failed));
    } finally {
      setBusy(false);
    }
  };
  useEffect(() => void run(() => setup('GET')), []);
  const p = state?.provider;
  const mine = state?.owners.find((o) => o.id === me);

  return <fieldset class="access-policy">
    <legend>{SETUP.title}</legend>
    <p>{SETUP.intro}</p>
    {!state ? (error ? <LoadError retry={() => void run(() => setup('GET'))}>{SSO.loadFailed}</LoadError> : <Skeleton label={SSO.loading} />) : editing ? <ProviderForm state={state} cancel={() => setEditing(false)}
      saved={(next) => { setState(next); setEditing(false); setNotice(next.owners.some((o) => o.id === me && o.connected) ? SETUP.saved : SETUP.nextStep); }} />
      : !p ? <><p>{SETUP.none}</p><Button onClick={() => { setNotice(''); setEditing(true); }}>{SETUP.setUp}</Button></> : <>
        <div class="member">
          <span><strong>{p.label}</strong><small>{SETUP.summary(p.issuer, p.connected)}</small></span>
          <Button disabled={busy} onClick={() => { setNotice(''); setEditing(true); }}>{SETUP.edit}</Button>
          {!p.required && <Button variant="danger" disabled={busy} onClick={() => setRemoving(true)}>{SETUP.remove}</Button>}
        </div>
        {mine && !mine.connected && <ConnectMine label={p.label} />}
        <Requirement key={String(p.required)} provider={p} owners={state.owners} me={me} busy={busy}
          change={(required, exempt) => void run(() => setup('PUT', '/sso/required', { required, exempt }), required ? SETUP.nowRequired : SETUP.nowOptional)} />
      </>}
    {!editing && !!state?.removed.length && <div class="rule-form">
      <h3>{SETUP.keptOut}</h3>
      <p>{SETUP.keptOutHint}</p>
      {state.removed.map((r) => <div class="member" key={r.id}>
        <span><strong>{r.name}</strong><small>{r.email && r.email + ' · '}{SETUP.removedOn(shortDay(r.at))}</small>
          {r.ties.map((t) => <small key={t.how + t.name}>{SETUP.tie[t.how](t.name)}</small>)}</span>
        <Button disabled={busy} aria-label={SETUP.letInName(r.name)}
          onClick={() => void run(() => setup('DELETE', '/sso/removed/' + encodeURIComponent(r.id)), letIn(r))}>{SETUP.letIn}</Button>
      </div>)}
    </div>}
    {removing && p && <Dialog title={SETUP.remove} onDismiss={() => setRemoving(false)}>
      <p>{SETUP.confirmRemove(p.label)}</p>
      <div class="confirm-actions">
        <Button onClick={() => setRemoving(false)}>{SETUP.cancel}</Button>
        <Button variant="danger" onClick={() => { setRemoving(false); void run(() => setup('DELETE'), SETUP.removed); }}>{SETUP.remove}</Button>
      </div>
    </Dialog>}
    {notice && <p role="status">{notice}</p>}
    {state && error && <Problem>{error}</Problem>}
  </fieldset>;
}

/** The owner's own round trip, which shows that the settings work. */
function ConnectMine({ label }: { label: string }) {
  const [password, setPassword] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const go = async () => {
    setBusy(true);
    setError('');
    try {
      const { url } = await send('/sso/connect', 'POST', SSO.cannotStart,
        password ? { currentPassword: password } : { assertion: await assertion('/password/begin') });
      if (typeof url !== 'string' || !/^https?:\/\//.test(url)) throw new Refused(SSO.cannotStart, 0, '');
      location.assign(url);
    } catch (e) {
      setBusy(false);
      setError(e instanceof Refused && e.status === 401 && password ? SSO.wrongPassword
        : e instanceof DOMException ? SSO.canceledPasskey : messageFrom(e, SSO.cannotStart));
    }
  };
  return <form class="rule-form" onSubmit={(e) => { e.preventDefault(); void go(); }}>
    <h3>{SETUP.connectMine}</h3>
    <p>{SSO.notConnected(label)}</p>
    <div class="rule-row">
      <label class="rule-field"><span>{SSO.confirmPassword}</span>
        <Input type="password" autoComplete="current-password" value={password} disabled={busy} onInput={(e) => { setPassword(e.currentTarget.value); setError(''); }} /></label>
      <Button type="submit" disabled={busy}>{busy ? SSO.leaving : password ? SSO.connect : SSO.connectPasskey}</Button>
    </div>
    {error && <Problem>{error}</Problem>}
  </form>;
}

/** Whether somebody without their password may ask for a mail. */
function ResetByMail() {
  const [state, setState] = useState<{ allowed: boolean; works: boolean }>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const run = async (allowed?: boolean) => {
    setBusy(true);
    setError('');
    try {
      const data = await send('/password/by-mail', allowed === undefined ? 'GET' : 'PUT', SSO.failed, allowed === undefined ? undefined : { allowed });
      setState({ allowed: data.allowed === true, works: data.works === true });
    } catch (e) {
      setError(messageFrom(e, SSO.failed));
    } finally {
      setBusy(false);
    }
  };
  useEffect(() => void run(), []);
  return <fieldset class="access-policy">
    <legend>{t('pages.SignInRules.forgotten_passwords')}</legend>
    <label class="check"><input type="checkbox" checked={!!state?.allowed} disabled={busy || !state} onChange={(e) => void run(e.currentTarget.checked)} /> {t('pages.SignInRules.people_can_ask_for_a')}</label>
    <p>{state?.allowed && !state.works && t('pages.SignInRules.it_starts_to_work_once_2')} {t('pages.SignInRules.two_step_sign_in_stays')}</p>
    {error && <Problem>{error}</Problem>}
  </fieldset>;
}

/** How people sign in: how long it lasts, and with whom. */
export function SignInRules({ me }: { me: string }) {
  return <><Limits /><ResetByMail /><IdentityProvider me={me} /></>;
}
