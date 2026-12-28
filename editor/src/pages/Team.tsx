import { Button, Dialog, Input, Select } from '../ui/controls';
import { useEffect, useId, useState } from 'preact/hooks';
import { csrfFromCookie } from '../auth/webauthn';
import { createInvite, fetchStatus, Explained, refusal } from '../auth/api';
import { roleLabel } from '../auth/roles';
import { asksWhere, choices, givesOf, loadOwnRoles, loadRoles, usePlaceNames, whereOf, type Gives, type Place, type Roles } from './roleChoice';
import { SHOWN_ONCE, useUnsaved } from '../ui/unsaved';
import { MEMBER, removal, type OpenReset, type Tie } from './memberSessionsWords';
import { MoreRules, ResetLink, SiteRoles, TwoStepPolicy } from './TeamAccess';
import { EditorAddress } from './EditorAddress';
import { readable, shortDay } from '../ui/time';
import { LoadError, Problem } from '../ui/loaded';
import { Field, Skeleton } from '../ui/kit';
import { Screen } from '../ui/Screen';
import { HostPart } from './hostParts';
import { t } from '../words';

interface Member { id: string; name: string; role: string; roleId?: string; roleName?: string; places?: Place[]; design: boolean; messages?: boolean; createdAt: number; twoFactor: boolean; passkeys: number; email?: string | null; sso?: boolean; byGroup?: boolean; hasAddress?: boolean; ties?: Tie[]; reset?: OpenReset | null }
interface Invite { id: string; role: string; roleName?: string; design: boolean; messages?: boolean; forWhom?: string | null; createdAt: number; expiresAt: number; usedAt: number | null; sender: string | null }

async function request(path: string, method = 'GET', body?: Gives & { design?: boolean; messages?: boolean }) {
  const res = await fetch('/api/auth/' + path, {
    method, headers: { 'content-type': 'application/json', 'x-csrf-token': csrfFromCookie(document.cookie) },
    body: body && JSON.stringify(body),
  });
  if (!res.ok) throw await refusal(res);
  return res.json();
}

const INVITED = { accepted: t('pages.Team.accepted'), expired: t('pages.Team.expired'), pending: t('pages.Team.pending') };

/** What can be switched on for one editor: the screens for the look of the site, and what visitors sent. */
const SWITCHES = {
  design: { name: t('pages.design.may'), hint: t('pages.design.mayHint'), given: (name: string) => t('pages.design.given', { name }), taken: (name: string) => t('pages.design.taken', { name }) },
  messages: { name: t('pages.Team.may_read_messages'), hint: t('pages.Team.may_read_messages_what'), given: (name: string) => t('pages.Team.messages_given', { name }), taken: (name: string) => t('pages.Team.messages_taken', { name }) },
};

export function MaySwitch({ of, on, set, busy, who }: { of: keyof typeof SWITCHES; on: boolean; set: (on: boolean) => void; busy: boolean; who?: string }) {
  const { name, hint } = SWITCHES[of];
  const id = useId();
  return <label class="access-choice may-design">
    <input type="checkbox" checked={on} disabled={busy} aria-describedby={who ? `may-${of}-hint` : id} aria-label={who && `${name}: ${who}`} onChange={e => {
      const next = e.currentTarget.checked;
      // The server decides; show its answer, not the click.
      if (who) e.currentTarget.checked = on;
      set(next);
    }} />
    <span>{name}{!who && <small id={id}>{hint}</small>}</span>
  </label>;
}

interface Asking {
  PlacesDialog: (typeof import('./OwnRoles'))['PlacesDialog'];
  title: string;
  places: Place[];
  save: (places: Place[]) => Promise<void>;
}

export function Team() {
  const [pending, setPending] = useState<{
    title: string; message: string; action: () => void; destructive?: boolean;
  }>();
  const [reset, setReset] = useState<Member>();
  const [members, setMembers] = useState<Member[]>([]);
  const [names] = usePlaceNames(members.flatMap(({ places }) => places ?? []));
  const [invites, setInvites] = useState<Invite[]>([]);
  const [more, setMore] = useState(false);
  const [me, setMe] = useState('');
  const [role, setRole] = useState('viewer');
  const [roles, setRoles] = useState<Roles>();
  const [mine, setMine] = useState('');
  /** Where somebody works, asked before they get a role that needs it. */
  const [asking, ask] = useState<Asking>();
  const [switched, setSwitched] = useState({ design: false, messages: false });
  /** Tells open invitations of one role apart. */
  const [forWhom, setForWhom] = useState('');
  const [link, setLink] = useState('');
  const [copied, setCopied] = useState('');
  const { mayClose } = useUnsaved(!!link && link !== copied, SHOWN_ONCE);
  const [busy, setBusy] = useState(true);
  const [error, setError] = useState('');
  const [notice, setNotice] = useState('');

  async function refresh() {
    const [status, users, batch, all] = await Promise.all([fetchStatus(), request('users'), request('invites'), loadRoles()]);
    if (!status.user || !Array.isArray(users.users) || !Array.isArray(batch.invites)) throw new Error();
    setMe(status.user.id);
    setMine(status.user.role);
    setRoles(all);
    setMembers(users.users);
    setInvites(batch.invites);
    setMore(batch.more);
  }
  async function run(action: () => Promise<unknown>, message = '', reload = true) {
    setBusy(true);
    setError('');
    setNotice('');
    try {
      await action();
      if (reload) await refresh();
      setNotice(message);
    } catch (e) {
      setError(e instanceof Explained ? e.message : t('pages.Team.couldnt_update_the_team_view'));
    } finally {
      setBusy(false);
    }
  }
  useEffect(() => { void run(refresh, '', false); }, []);
  const named = (value: string) => roles?.roles.find(({ id }) => id === value)?.name ?? roleLabel(value);
  /** The site gave it its name, so it is written as it is. */
  const own = (value: string) => !!roles?.roles.some(({ id }) => id === value);
  const roleOf = (m: { role: string; roleId?: string }) => m.roleId ?? m.role;
  const change = (m: Member, gives: Gives, message: string) => request('users/' + encodeURIComponent(m.id), 'PATCH', gives).then(refresh).then(() => setNotice(message));
  const invite = async (gives: Gives) => {
    setLink(await createInvite({ ...gives, ...forWhom.trim() && { forWhom: forWhom.trim() } }, switched));
    setForWhom('');
  };
  const askWhere = async (title: string, places: Place[], save: Asking['save']) => {
    const { PlacesDialog } = await loadOwnRoles();
    ask({ PlacesDialog, title, places, save });
  };
  /** Nobody changes somebody who may do more than they. */
  const gives = (m: Member) => (m.roleId ? roles?.roles.find(({ id }) => id === m.roleId)
    : roles?.builtIn.find(({ role: one }) => one === m.role))?.mayGive !== false;
  const offered = choices(roles);
  const editors = roles?.builtIn.find((one) => one.role === 'editor');
  const switches = (['design', 'messages'] as const).filter((of) => (of === 'design' ? editors?.mayGiveDesign : editors?.mayGiveMessages) !== false);

  return <Screen><div class="team-view">
    {pending && <Dialog title={pending.title} onDismiss={() => setPending(undefined)}>
      <p>{pending.message}</p>
      <div class="confirm-actions">
        <Button onClick={() => setPending(undefined)}>{t('pages.Team.cancel')}</Button>
        <Button variant={pending.destructive ? 'danger' : 'primary'} onClick={() => {
          setPending(undefined);
          pending.action();
        }}>{pending.title}</Button>
      </div>
    </Dialog>}
    {reset && <ResetLink id={reset.id} name={reset.name} twoFactor={reset.twoFactor} close={() => { setReset(undefined); void run(refresh, '', false); }} />}
    {asking && <asking.PlacesDialog title={asking.title} places={asking.places} save={asking.save} close={() => ask(undefined)} />}
    <aside class="invite-box">
      <h2>{t('pages.Team.invite_a_teammate')}</h2>
      {link ? <>
        <p>{own(role) ? t('pages.Team.share_link_of_own', { role: named(role) }) : t('pages.Team.share_this_link_privately_it', { role: named(role).toLowerCase() })}</p>
        <Input readOnly aria-label={t('pages.Team.invitation_link')} value={link} onFocus={e => e.currentTarget.select()} onCopy={() => setCopied(link)} />
        <Button variant="primary" onClick={async () => {
          try { await navigator.clipboard.writeText(link); setCopied(link); setNotice(t('pages.Team.link_copied')); }
          catch { setNotice(t('pages.Team.select_the_link_and_copy')); }
        }}>{t('pages.Team.copy_link')}</Button>
        <EditorAddress label={t('pages.Team.afterwards_they_sign_in_at')} />
        <Button onClick={() => { if (!mayClose()) return; setLink(''); setNotice(''); }}>{t('pages.Team.done')}</Button>
      </> : <>
        <p>{t('pages.Team.choose_what_they_can_do')}</p>
        <Select aria-label={t('pages.Team.invite_role')} disabled={busy} value={role}
          onChange={e => setRole(e.currentTarget.value)}>
          {offered.map(r => <option key={r.value} value={r.value}>{r.label} · {r.detail}</option>)}
        </Select>
        {role === 'editor' && switches.map((of) => <MaySwitch key={of} of={of} on={switched[of]} set={(on) => setSwitched({ ...switched, [of]: on })} busy={busy} />)}
        <Field label={t('pages.Team.for_whom')} help={t('pages.Team.for_whom_help')}>
          {(field) => <Input {...field} maxLength={64} autoComplete="off" disabled={busy} value={forWhom} onInput={(e) => setForWhom(e.currentTarget.value)} />}
        </Field>
        <Button variant="primary" disabled={busy} onClick={() => run(async () => {
          const gives = givesOf(role, roles);
          if (asksWhere(role, roles)) await askWhere(t('pages.Team.where'), [], (places) => invite({ ...gives, places }));
          else await invite(gives);
        })}>{t('pages.Team.create_invite_link')}</Button>
      </>}
      {location.hostname === 'localhost' && <small>{t('pages.Team.local_links_work_on_this')}</small>}
      {notice && <p role="status">{notice}</p>}
    </aside>
    <div>
      {error && (me ? <Problem>{error}</Problem> : <LoadError retry={() => void run(refresh, '', false)}>{t('pages.Team.failed')}</LoadError>)}
      {!me && !error && <Skeleton rows label={t('pages.Team.loading')} />}
      {!!me && <h2>{t('pages.Team.members', { count: members.length })}</h2>}
      {members.some(m => m.role === 'editor') && switches.map((of) => <p key={of} id={`may-${of}-hint`} class="muted">{SWITCHES[of].name}: {SWITCHES[of].hint}</p>)}
      {members.map(m => <div class="member" key={m.id}>
        <span class="initial" aria-hidden="true">{Array.from(m.name)[0]}</span>
        <span><strong>{m.name}{m.id === me && t('pages.Team.you')}</strong><small>{t('pages.Team.joined', { value: shortDay(m.createdAt) })}
          {m.twoFactor ? t('pages.Team.two_step_sign_in_on') : m.passkeys ? t('pages.Team.uses_a_passkey') : ''}</small>
          {m.role === 'custom' && m.places && <small>{!m.places.length ? t('pages.Team.works_nowhere') : whereOf(m.places, names) ? t('pages.Team.works_at', { where: whereOf(m.places, names) }) : t('pages.Team.works_on', { count: m.places.length })}
            {m.id !== me && !m.byGroup && asksWhere(roleOf(m), roles) && <> <Button disabled={busy} aria-label={t('pages.Team.where_for', { name: m.name })} onClick={() => void run(() =>
              askWhere(t('pages.Team.where_for', { name: m.name }), m.places ?? [], (places) => change(m, { ...givesOf(roleOf(m), roles), places }, t('pages.Team.role_updated'))), '', false)}>{t('pages.Team.where')}</Button></>}</small>}
          {m.reset && <small class="open-reset">{MEMBER.link(m.reset, readable(m.reset.expiresAt))}
            <Button disabled={busy} aria-label={MEMBER.endLinkOf(m.name)} onClick={() => setPending({
              title: MEMBER.endLink,
              message: MEMBER.linkGone,
              destructive: true,
              action: () => void run(() => request(`users/${encodeURIComponent(m.id)}/reset`, 'DELETE'), MEMBER.linkEnded),
            })}>{MEMBER.endLink}</Button></small>}</span>
        {m.id === me || !gives(m) ? <span class="state">{m.roleName ?? roleLabel(m.role)}</span> : <>
          <Select aria-label={t('pages.Team.role_for', { name: m.name })} value={m.byGroup ? '' : roleOf(m)} disabled={busy} onChange={e => {
            const next = e.currentTarget.value;
            e.currentTarget.value = m.byGroup ? '' : roleOf(m);
            const to = { ...givesOf(next, roles) };
            if (next && asksWhere(next, roles)) void run(() => askWhere(t('pages.Team.where_for', { name: m.name }), m.places ?? [], (places) =>
              change(m, { ...to, places }, t('pages.Team.role_updated'))), '', false);
            else if (next) setPending({
              title: t('pages.Team.change_role'),
              message: (own(next) ? t('pages.Team.change_to_own', { name: m.name, role: named(next) }) : t('pages.Team.change', { name: m.name, role: named(next).toLowerCase() })) + ' ' + (next === 'owner'
                ? t('pages.Team.owners_have_full_administrative_access')
                : choices(roles).find(r => r.value === next)?.detail + '.') + (m.byGroup ? ' ' + MEMBER.byGroup : ''),
              action: () => void run(() => request('users/' + encodeURIComponent(m.id), 'PATCH', to), t('pages.Team.role_updated')),
            });
          }}>
            {/* Every role can be given by hand then, also the one they have. */}
            {m.byGroup && <option value="">{MEMBER.fromGroup(m.roleName ?? roleLabel(m.role))}</option>}
            {choices(roles, { owner: true, with: roleOf(m) }).map(r => <option key={r.value} value={r.value}>{r.label}</option>)}
          </Select>
          {m.role === 'editor' && <div class="may-switches">{switches.map((of) => <MaySwitch key={of} of={of} on={!!m[of]} busy={busy} who={m.name} set={on => void run(
            () => request('users/' + encodeURIComponent(m.id), 'PATCH', { role: m.role, [of]: on }),
            on ? SWITCHES[of].given(m.name) : SWITCHES[of].taken(m.name))} />)}</div>}
          <Button disabled={busy} aria-label={t('pages.Team.reset_sign_in_for', { name: m.name })} onClick={() => setReset(m)}>{t('pages.Team.reset_sign_in')}</Button>
          <Button disabled={busy} onClick={() => {
            setPending({
              title: t('pages.Team.remove_member'),
              message: removal(m, invites.some(i => !i.usedAt && i.expiresAt > Date.now()) || members.some(o => o.reset && o !== m)),
              destructive: true,
              action: () => void run(() => request('users/' + encodeURIComponent(m.id), 'DELETE'), t('pages.Team.member_removed')),
            });
          }}>{t('pages.Team.remove')}</Button>
        </>}
      </div>)}
      {mine === 'owner' && <SiteRoles changed={setRoles} />}
      {mine === 'owner' && <TwoStepPolicy own={!!roles?.roles.length} />}
      {mine === 'owner' && <MoreRules me={me} />}
      {!!me && <h2>{t('pages.Team.invitations')}</h2>}
      {!!me && !invites.length && !busy && <p>{t('pages.Team.no_invitations_yet')}</p>}
      {invites.map(i => {
        const state = i.usedAt ? 'accepted' : i.expiresAt <= Date.now() ? 'expired' : 'pending';
        return <div class="member" key={i.id}>
          <span><strong>{i.forWhom && i.forWhom + ' · '}{t('pages.Team.invitation', { role: i.roleName ?? roleLabel(i.role) })}{i.design && `, ${t('pages.design.short')}`}{i.messages && `, ${t('pages.Team.messages_short')}`}</strong>
            <small>{t('pages.Team.created_by', { sender: i.sender || t('pages.Team.former_member'), createdAt: readable(i.createdAt) })}</small>
            <small>{i.usedAt ? t('pages.Team.accepted_2', { when: readable(i.usedAt) }) : state === 'expired' ? t('pages.Team.expired_2', { when: readable(i.expiresAt) }) : t('pages.Team.expires', { when: readable(i.expiresAt) })}</small>
          </span>
          <span class={'state ' + state}>{INVITED[state]}</span>
          {state === 'pending' && <Button disabled={busy} onClick={() => {
            setPending({
              title: t('pages.Team.revoke_invitation'),
              message: t('pages.Team.the_invitation_link_will_stop'),
              destructive: true,
              action: () => void run(async () => {
                await request('invites/' + encodeURIComponent(i.id), 'DELETE');
                setLink('');
              }, t('pages.Team.invitation_revoked')),
            });
          }}>{t('pages.Team.revoke')}</Button>}
        </div>;
      })}
      {more && <Button disabled={busy} onClick={() => run(async () => {
        const batch = await request('invites?offset=' + invites.length);
        setInvites(invites.concat(batch.invites));
        setMore(batch.more);
      }, '', false)}>{t('pages.Team.older_invitations')}</Button>}
      {mine === 'owner' && <HostPart part="SupportDoor" />}
    </div>
  </div></Screen>;
}
