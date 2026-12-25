import { Button, Dialog, Input, Select } from '../ui/controls';
import { useEffect, useId, useState } from 'preact/hooks';
import { csrfFromCookie } from '../auth/webauthn';
import { createInvite, fetchStatus, Explained, refusal } from '../auth/api';
import { INVITE_ROLES, isInviteRole, roleLabel, type InviteRole } from '../auth/roles';
import { SHOWN_ONCE, useUnsaved } from '../ui/unsaved';
import { MEMBER, removal, type OpenReset, type Tie } from './memberSessionsWords';
import { MoreRules, ResetLink, TwoStepPolicy } from './TeamAccess';
import { EditorAddress } from './EditorAddress';
import { readable, shortDay } from '../ui/time';
import { LoadError, Problem } from '../ui/loaded';
import { Skeleton } from '../ui/kit';
import { Screen } from '../ui/Screen';
import { HostPart } from './hostParts';
import { t } from '../words';

interface Member { id: string; name: string; role: string; design: boolean; createdAt: number; twoFactor: boolean; passkeys: number; email?: string | null; sso?: boolean; byGroup?: boolean; hasAddress?: boolean; ties?: Tie[]; reset?: OpenReset | null }
interface Invite { id: string; role: string; design: boolean; createdAt: number; expiresAt: number; usedAt: number | null; sender: string | null }

async function request(path: string, method = 'GET', body?: { role: string; design?: boolean }) {
  const res = await fetch('/api/auth/' + path, {
    method, headers: { 'content-type': 'application/json', 'x-csrf-token': csrfFromCookie(document.cookie) },
    body: body && JSON.stringify(body),
  });
  if (!res.ok) throw await refusal(res);
  return res.json();
}

const INVITED = { accepted: t('pages.Team.accepted'), expired: t('pages.Team.expired'), pending: t('pages.Team.pending') };

/** Whether an editor sees the screens for the look of the site. */
export function MayDesign({ on, set, busy, who }: { on: boolean; set: (on: boolean) => void; busy: boolean; who?: string }) {
  const id = useId();
  return <label class="access-choice may-design">
    <input type="checkbox" checked={on} disabled={busy} aria-describedby={who ? 'may-design-hint' : id} aria-label={who && `${t('pages.design.may')}: ${who}`} onChange={e => {
      const next = e.currentTarget.checked;
      // The server decides; show its answer, not the click.
      if (who) e.currentTarget.checked = on;
      set(next);
    }} />
    <span>{t('pages.design.may')}{!who && <small id={id}>{t('pages.design.mayHint')}</small>}</span>
  </label>;
}

export function Team() {
  const [pending, setPending] = useState<{
    title: string; message: string; action: () => void; destructive?: boolean;
  }>();
  const [reset, setReset] = useState<Member>();
  const [members, setMembers] = useState<Member[]>([]);
  const [invites, setInvites] = useState<Invite[]>([]);
  const [more, setMore] = useState(false);
  const [me, setMe] = useState('');
  const [role, setRole] = useState<InviteRole>('viewer');
  const [design, setDesign] = useState(false);
  const [link, setLink] = useState('');
  const [copied, setCopied] = useState('');
  const { mayClose } = useUnsaved(!!link && link !== copied, SHOWN_ONCE);
  const [busy, setBusy] = useState(true);
  const [error, setError] = useState('');
  const [notice, setNotice] = useState('');

  async function refresh() {
    const [status, users, batch] = await Promise.all([fetchStatus(), request('users'), request('invites')]);
    if (status.user?.role !== 'owner' || !Array.isArray(users.users) || !Array.isArray(batch.invites)) throw new Error();
    setMe(status.user.id);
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
    <aside class="invite-box">
      <h2>{t('pages.Team.invite_a_teammate')}</h2>
      {link ? <>
        <p>{t('pages.Team.share_this_link_privately_it', { role: roleLabel(role).toLowerCase() })}</p>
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
          onChange={e => { if (isInviteRole(e.currentTarget.value)) setRole(e.currentTarget.value); }}>
          {INVITE_ROLES.map(r => <option key={r.role} value={r.role}>{r.label} · {r.detail}</option>)}
        </Select>
        {role === 'editor' && <MayDesign on={design} set={setDesign} busy={busy} />}
        <Button variant="primary" disabled={busy} onClick={() => run(async () => setLink(await createInvite(role, design)))}>{t('pages.Team.create_invite_link')}</Button>
      </>}
      {location.hostname === 'localhost' && <small>{t('pages.Team.local_links_work_on_this')}</small>}
      {notice && <p role="status">{notice}</p>}
    </aside>
    <div>
      {error && (me ? <Problem>{error}</Problem> : <LoadError retry={() => void run(refresh, '', false)}>{t('pages.Team.failed')}</LoadError>)}
      {!me && !error && <Skeleton rows label={t('pages.Team.loading')} />}
      {!!me && <h2>{t('pages.Team.members', { count: members.length })}</h2>}
      {members.some(m => m.role === 'editor') && <p id="may-design-hint" class="muted">{t('pages.design.may')}: {t('pages.design.mayHint')}</p>}
      {members.map(m => <div class="member" key={m.id}>
        <span class="initial" aria-hidden="true">{Array.from(m.name)[0]}</span>
        <span><strong>{m.name}{m.id === me && t('pages.Team.you')}</strong><small>{t('pages.Team.joined', { value: shortDay(m.createdAt) })}
          {m.twoFactor ? t('pages.Team.two_step_sign_in_on') : m.passkeys ? t('pages.Team.uses_a_passkey') : ''}</small>
          {m.reset && <small class="open-reset">{MEMBER.link(m.reset, readable(m.reset.expiresAt))}
            <Button disabled={busy} aria-label={MEMBER.endLinkOf(m.name)} onClick={() => setPending({
              title: MEMBER.endLink,
              message: MEMBER.linkGone,
              destructive: true,
              action: () => void run(() => request(`users/${encodeURIComponent(m.id)}/reset`, 'DELETE'), MEMBER.linkEnded),
            })}>{MEMBER.endLink}</Button></small>}</span>
        {m.id === me ? <span class="state">{t('pages.Team.owner')}</span> : <>
          <Select aria-label={t('pages.Team.role_for', { name: m.name })} value={m.byGroup ? '' : m.role} disabled={busy} onChange={e => {
            const next = e.currentTarget.value;
            e.currentTarget.value = m.byGroup ? '' : m.role;
            if (next) setPending({
              title: t('pages.Team.change_role'),
              message: t('pages.Team.change', { name: m.name, role: roleLabel(next).toLowerCase() }) + ' ' + (next === 'owner'
                ? t('pages.Team.owners_have_full_administrative_access')
                : INVITE_ROLES.find(r => r.role === next)?.detail + '.') + (m.byGroup ? ' ' + MEMBER.byGroup : ''),
              action: () => void run(() => request('users/' + encodeURIComponent(m.id), 'PATCH', { role: next }), t('pages.Team.role_updated')),
            });
          }}>
            {/* Every role can be given by hand then, also the one they have. */}
            {m.byGroup && <option value="">{MEMBER.fromGroup(roleLabel(m.role))}</option>}
            {INVITE_ROLES.map(r => <option key={r.role} value={r.role}>{r.label}</option>)}<option value="owner">{t('pages.Team.owner')}</option>
          </Select>
          {m.role === 'editor' && <MayDesign on={m.design} busy={busy} who={m.name} set={on => void run(
            () => request('users/' + encodeURIComponent(m.id), 'PATCH', { role: m.role, design: on }),
            on ? t('pages.design.given', { name: m.name }) : t('pages.design.taken', { name: m.name }))} />}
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
      {me && <TwoStepPolicy />}
      {me && <MoreRules me={me} />}
      {!!me && <h2>{t('pages.Team.invitations')}</h2>}
      {!!me && !invites.length && !busy && <p>{t('pages.Team.no_invitations_yet')}</p>}
      {invites.map(i => {
        const state = i.usedAt ? 'accepted' : i.expiresAt <= Date.now() ? 'expired' : 'pending';
        return <div class="member" key={i.id}>
          <span><strong>{t('pages.Team.invitation', { role: roleLabel(i.role) })}{i.design && `, ${t('pages.design.short')}`}</strong>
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
      {!!me && <HostPart part="SupportDoor" />}
    </div>
  </div></Screen>;
}
