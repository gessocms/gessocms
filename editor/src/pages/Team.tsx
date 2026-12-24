import { Button, Dialog, Input, Select } from '../ui/controls';
import { useEffect, useId, useState } from 'preact/hooks';
import { csrfFromCookie } from '../auth/webauthn';
import { createInvite, fetchStatus, Explained, refusal } from '../auth/api';
import { INVITE_ROLES, isInviteRole, roleLabel, type InviteRole } from '../auth/roles';
import { SHOWN_ONCE, useUnsaved } from '../ui/unsaved';
import { designWords } from '../words/design';
import { ResetLink, TwoStepPolicy } from './TeamAccess';

interface Member { id: string; name: string; role: string; design: boolean; createdAt: number; twoFactor: boolean; passkeys: number }
interface Invite { id: string; role: string; design: boolean; createdAt: number; expiresAt: number; usedAt: number | null; sender: string | null }
const date = (ms: number) => new Date(ms).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });

async function request(path: string, method = 'GET', body?: { role: string; design?: boolean }) {
  const res = await fetch('/api/auth/' + path, {
    method, headers: { 'content-type': 'application/json', 'x-csrf-token': csrfFromCookie(document.cookie) },
    body: body && JSON.stringify(body),
  });
  if (!res.ok) throw await refusal(res);
  return res.json();
}

/** Whether an editor sees the screens for the look of the site. */
export function MayDesign({ on, set, busy, who }: { on: boolean; set: (on: boolean) => void; busy: boolean; who?: string }) {
  const id = useId();
  return <label class="access-choice may-design">
    <input type="checkbox" checked={on} disabled={busy} aria-describedby={who ? 'may-design-hint' : id} aria-label={who && `${designWords.may}: ${who}`} onChange={e => {
      const next = e.currentTarget.checked;
      // The server decides; show its answer, not the click.
      if (who) e.currentTarget.checked = on;
      set(next);
    }} />
    <span>{designWords.may}{!who && <small id={id}>{designWords.mayHint}</small>}</span>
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
    {reset && <ResetLink id={reset.id} name={reset.name} twoFactor={reset.twoFactor} close={() => setReset(undefined)} />}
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
        {role === 'editor' && <MayDesign on={design} set={setDesign} busy={busy} />}
        <Button variant="primary" disabled={busy} onClick={() => run(async () => setLink(await createInvite(role, design)))}>Create invite link</Button>
      </>}
      {location.hostname === 'localhost' && <small>Local links work on this computer in a signed-out browser profile.</small>}
      {notice && <p role="status">{notice}</p>}
    </aside>
    <div>
      {error && <p role="alert">{error} <Button onClick={() => run(refresh, '', false)}>Refresh</Button></p>}
      <h2>Members · {members.length}</h2>
      {members.some(m => m.role === 'editor') && <p id="may-design-hint" class="muted">{designWords.may}: {designWords.mayHint}</p>}
      {members.map(m => <div class="member" key={m.id}>
        <span class="initial" aria-hidden="true">{Array.from(m.name)[0]}</span>
        <span><strong>{m.name}{m.id === me && ' (you)'}</strong><small>Joined {new Date(m.createdAt).toLocaleDateString()}
          {m.twoFactor ? ' · Two-step sign-in on' : m.passkeys ? ' · Uses a passkey' : ''}</small></span>
        {m.id === me ? <span class="state">Owner</span> : <>
          <Select aria-label={'Role for ' + m.name} value={m.role} disabled={busy} onChange={e => {
            const next = e.currentTarget.value;
            e.currentTarget.value = m.role;
            if (next !== m.role) setPending({
              title: 'Change role',
              message: 'Change ' + m.name + ' to ' + roleLabel(next).toLowerCase() + '? ' + (next === 'owner'
                ? 'Owners have full administrative access.'
                : INVITE_ROLES.find(r => r.role === next)?.detail + '.'),
              action: () => void run(() => request('users/' + encodeURIComponent(m.id), 'PATCH', { role: next }), 'Role updated.'),
            });
          }}>
            {INVITE_ROLES.map(r => <option key={r.role} value={r.role}>{r.label}</option>)}<option value="owner">Owner</option>
          </Select>
          {m.role === 'editor' && <MayDesign on={m.design} busy={busy} who={m.name} set={on => void run(
            () => request('users/' + encodeURIComponent(m.id), 'PATCH', { role: m.role, design: on }),
            on ? designWords.given(m.name) : designWords.taken(m.name))} />}
          <Button disabled={busy} aria-label={'Reset sign-in for ' + m.name} onClick={() => setReset(m)}>Reset sign-in</Button>
          <Button variant="danger" disabled={busy} onClick={() => {
            setPending({
              title: 'Remove member',
              message: 'Permanently remove ' + m.name + ' and their sign-in credentials?',
              destructive: true,
              action: () => void run(() => request('users/' + encodeURIComponent(m.id), 'DELETE'), 'Member removed.'),
            });
          }}>Remove</Button>
        </>}
      </div>)}
      {me && <TwoStepPolicy />}
      <h2>Invitations</h2>
      {!invites.length && !busy && <p>No invitations yet.</p>}
      {invites.map(i => {
        const state = i.usedAt ? 'Accepted' : i.expiresAt <= Date.now() ? 'Expired' : 'Pending';
        return <div class="member" key={i.id}>
          <span><strong>{roleLabel(i.role)} invitation{i.design && `, ${designWords.short}`}</strong>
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
