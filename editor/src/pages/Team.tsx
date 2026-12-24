import { Button, Dialog, Input, Select } from '../ui/controls';
import { useEffect, useState } from 'preact/hooks';
import { csrfFromCookie } from '../auth/webauthn';
import { createInvite, fetchStatus, Explained, refusal } from '../auth/api';
import { INVITE_ROLES, isInviteRole, roleLabel, type InviteRole } from '../auth/roles';
import { SHOWN_ONCE, useUnsaved } from '../ui/unsaved';
import { MEMBER, removal, type OpenReset, type Tie } from './memberSessionsWords';
import { MoreRules, ResetLink, TwoStepPolicy } from './TeamAccess';

interface Member { id: string; name: string; role: string; createdAt: number; twoFactor: boolean; passkeys: number; email?: string | null; sso?: boolean; byGroup?: boolean; hasAddress?: boolean; ties?: Tie[]; reset?: OpenReset | null }
interface Invite { id: string; role: string; createdAt: number; expiresAt: number; usedAt: number | null; sender: string | null }
const date = (ms: number) => new Date(ms).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });

async function request(path: string, method = 'GET', role?: string) {
  const res = await fetch('/api/auth/' + path, {
    method, headers: { 'content-type': 'application/json', 'x-csrf-token': csrfFromCookie(document.cookie) },
    body: role ? JSON.stringify({ role }) : undefined,
  });
  if (!res.ok) throw await refusal(res);
  return res.json();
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
      setError(e instanceof Explained ? e.message : 'Couldn’t update the team view. Refresh to check the latest changes.');
    } finally {
      setBusy(false);
    }
  }
  useEffect(() => { void run(refresh, '', false); }, []);

  return <section class="team-view">
    {pending && <Dialog title={pending.title} onDismiss={() => setPending(undefined)}>
      <p>{pending.message}</p>
      <div class="confirm-actions">
        <Button onClick={() => setPending(undefined)}>Cancel</Button>
        <Button variant={pending.destructive ? 'danger' : 'primary'} onClick={() => {
          setPending(undefined);
          pending.action();
        }}>{pending.title}</Button>
      </div>
    </Dialog>}
    {reset && <ResetLink id={reset.id} name={reset.name} twoFactor={reset.twoFactor} close={() => { setReset(undefined); void run(refresh, '', false); }} />}
    <aside class="invite-box">
      <h2>Invite a teammate</h2>
      {link ? <>
        <p>Share this {roleLabel(role).toLowerCase()} link privately. It works once and expires in 72 hours.</p>
        <Input readOnly aria-label="Invitation link" value={link} onFocus={e => e.currentTarget.select()} onCopy={() => setCopied(link)} />
        <Button variant="primary" onClick={async () => {
          try { await navigator.clipboard.writeText(link); setCopied(link); setNotice('Link copied.'); }
          catch { setNotice('Select the link and copy it manually.'); }
        }}>Copy link</Button>
        <Button onClick={() => { if (!mayClose()) return; setLink(''); setNotice(''); }}>Done</Button>
      </> : <>
        <p>Choose what they can do on this site.</p>
        <Select aria-label="Invite role" disabled={busy} value={role}
          onChange={e => { if (isInviteRole(e.currentTarget.value)) setRole(e.currentTarget.value); }}>
          {INVITE_ROLES.map(r => <option key={r.role} value={r.role}>{r.label} · {r.detail}</option>)}
        </Select>
        <Button variant="primary" disabled={busy} onClick={() => run(async () => setLink(await createInvite(role)))}>Create invite link</Button>
      </>}
      {location.hostname === 'localhost' && <small>Local links work on this computer in a signed-out browser profile.</small>}
      {notice && <p role="status">{notice}</p>}
    </aside>
    <div>
      {error && <p role="alert">{error} <Button onClick={() => run(refresh, '', false)}>Refresh</Button></p>}
      <h2>Members · {members.length}</h2>
      {members.map(m => <div class="member" key={m.id}>
        <span class="initial" aria-hidden="true">{Array.from(m.name)[0]}</span>
        <span><strong>{m.name}{m.id === me && ' (you)'}</strong><small>Joined {new Date(m.createdAt).toLocaleDateString()}
          {m.twoFactor ? ' · Two-step sign-in on' : m.passkeys ? ' · Uses a passkey' : ''}</small>
          {m.reset && <small class="open-reset">{MEMBER.link(m.reset, date(m.reset.expiresAt))}
            <Button disabled={busy} aria-label={MEMBER.endLinkOf(m.name)} onClick={() => setPending({
              title: MEMBER.endLink,
              message: MEMBER.linkGone,
              destructive: true,
              action: () => void run(() => request(`users/${encodeURIComponent(m.id)}/reset`, 'DELETE'), MEMBER.linkEnded),
            })}>{MEMBER.endLink}</Button></small>}</span>
        {m.id === me ? <span class="state">Owner</span> : <>
          <Select aria-label={'Role for ' + m.name} value={m.byGroup ? '' : m.role} disabled={busy} onChange={e => {
            const next = e.currentTarget.value;
            e.currentTarget.value = m.byGroup ? '' : m.role;
            if (next) setPending({
              title: 'Change role',
              message: 'Change ' + m.name + ' to ' + roleLabel(next).toLowerCase() + '? ' + (next === 'owner'
                ? 'Owners have full administrative access.'
                : INVITE_ROLES.find(r => r.role === next)?.detail + '.') + (m.byGroup ? ' ' + MEMBER.byGroup : ''),
              action: () => void run(() => request('users/' + encodeURIComponent(m.id), 'PATCH', next), 'Role updated.'),
            });
          }}>
            {/* Every role can be given by hand then, also the one they have. */}
            {m.byGroup && <option value="">{MEMBER.fromGroup(roleLabel(m.role))}</option>}
            {INVITE_ROLES.map(r => <option key={r.role} value={r.role}>{r.label}</option>)}<option value="owner">Owner</option>
          </Select>
          <Button disabled={busy} aria-label={'Reset sign-in for ' + m.name} onClick={() => setReset(m)}>Reset sign-in</Button>
          <Button variant="danger" disabled={busy} onClick={() => {
            setPending({
              title: 'Remove member',
              message: removal(m, invites.some(i => !i.usedAt && i.expiresAt > Date.now()) || members.some(o => o.reset && o !== m)),
              destructive: true,
              action: () => void run(() => request('users/' + encodeURIComponent(m.id), 'DELETE'), 'Member removed.'),
            });
          }}>Remove</Button>
        </>}
      </div>)}
      {me && <TwoStepPolicy />}
      {me && <MoreRules me={me} />}
      <h2>Invitations</h2>
      {!invites.length && !busy && <p>No invitations yet.</p>}
      {invites.map(i => {
        const state = i.usedAt ? 'Accepted' : i.expiresAt <= Date.now() ? 'Expired' : 'Pending';
        return <div class="member" key={i.id}>
          <span><strong>{roleLabel(i.role)} invitation</strong>
            <small>Created by {i.sender || 'former member'} · {date(i.createdAt)}</small>
            <small>{i.usedAt ? 'Accepted ' + date(i.usedAt) : (state === 'Expired' ? 'Expired ' : 'Expires ') + date(i.expiresAt)}</small>
          </span>
          <span class={'state ' + state.toLowerCase()}>{state}</span>
          {state === 'Pending' && <Button variant="danger" disabled={busy} onClick={() => {
            setPending({
              title: 'Revoke invitation',
              message: 'The invitation link will stop working immediately.',
              destructive: true,
              action: () => void run(async () => {
                await request('invites/' + encodeURIComponent(i.id), 'DELETE');
                setLink('');
              }, 'Invitation revoked.'),
            });
          }}>Revoke</Button>}
        </div>;
      })}
      {more && <Button disabled={busy} onClick={() => run(async () => {
        const batch = await request('invites?offset=' + invites.length);
        setInvites(invites.concat(batch.invites));
        setMore(batch.more);
      }, '', false)}>Older invitations</Button>}
    </div>
  </section>;
}
