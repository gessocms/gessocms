import { useEffect, useState } from 'preact/hooks';
import { csrfFromCookie } from '../auth/webauthn';
import { createInvite, fetchStatus } from '../auth/api';

interface Member { id: string; name: string; role: string; createdAt: number }
interface Invite { id: string; role: string; createdAt: number; expiresAt: number; usedAt: number | null; sender: string | null }
const date = (ms: number) => new Date(ms).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });

async function request(path: string, method = 'GET', role?: string) {
  const res = await fetch('/api/auth/' + path, {
    method, headers: { 'content-type': 'application/json', 'x-csrf-token': csrfFromCookie(document.cookie) },
    body: role ? JSON.stringify({ role }) : undefined,
  });
  if (!res.ok) throw new Error();
  return res.json();
}

export function Team() {
  const [members, setMembers] = useState<Member[]>([]);
  const [invites, setInvites] = useState<Invite[]>([]);
  const [more, setMore] = useState(false);
  const [me, setMe] = useState('');
  const [role, setRole] = useState<'viewer' | 'editor'>('viewer');
  const [link, setLink] = useState('');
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
    } catch {
      setError('Couldn’t update the team view. Refresh to check the latest changes.');
    } finally {
      setBusy(false);
    }
  }
  useEffect(() => { void run(refresh, '', false); }, []);

  return <section class="team-view">
    <aside class="invite-box">
      <h2>Invite a teammate</h2>
      {link ? <>
        <p>Share this {role} link privately. It works once and expires in 72 hours.</p>
        <input readOnly aria-label="Invitation link" value={link} onFocus={e => e.currentTarget.select()} />
        <button class="primary" onClick={async () => {
          try { await navigator.clipboard.writeText(link); setNotice('Link copied.'); }
          catch { setNotice('Select the link and copy it manually.'); }
        }}>Copy link</button>
        <button class="quiet" onClick={() => { setLink(''); setNotice(''); }}>Done</button>
      </> : <>
        <p>Choose what they can do on this site.</p>
        <select aria-label="Invite role" disabled={busy} value={role}
          onChange={e => setRole(e.currentTarget.value === 'editor' ? 'editor' : 'viewer')}>
          <option value="viewer">Viewer · Read only</option>
          <option value="editor">Editor · Edit and publish</option>
        </select>
        <button class="primary" disabled={busy} onClick={() => run(async () => setLink(await createInvite(role)))}>Create invite link</button>
      </>}
      {location.hostname === 'localhost' && <small>Local links work on this computer in a signed-out browser profile.</small>}
      {notice && <p role="status">{notice}</p>}
    </aside>
    <div>
      {error && <p role="alert">{error} <button class="quiet" onClick={() => run(refresh, '', false)}>Refresh</button></p>}
      <h2>Members · {members.length}</h2>
      {members.map(m => <div class="member" key={m.id}>
        <span class="initial" aria-hidden="true">{Array.from(m.name)[0]}</span>
        <span><strong>{m.name}{m.id === me && ' (you)'}</strong><small>Joined {new Date(m.createdAt).toLocaleDateString()}</small></span>
        {m.id === me ? <span class="state">Owner</span> : <>
          <select aria-label={'Role for ' + m.name} value={m.role} disabled={busy} onChange={e => {
            const next = e.currentTarget.value;
            e.currentTarget.value = m.role;
            if (confirm('Change ' + m.name + ' to ' + next + '?' + (next === 'owner' ? ' Owners have full administrative access.' : ''))) {
              void run(() => request('users/' + encodeURIComponent(m.id), 'PATCH', next), 'Role updated.');
            }
          }}>
            <option value="viewer">Viewer</option><option value="editor">Editor</option><option value="owner">Owner</option>
          </select>
          <button class="quiet danger" disabled={busy} onClick={() => {
            if (confirm('Permanently remove ' + m.name + ' and their sign-in credentials?')) {
              void run(() => request('users/' + encodeURIComponent(m.id), 'DELETE'), 'Member removed.');
            }
          }}>Remove</button>
        </>}
      </div>)}
      <h2>Invitations</h2>
      {!invites.length && !busy && <p>No invitations yet.</p>}
      {invites.map(i => {
        const state = i.usedAt ? 'Accepted' : i.expiresAt <= Date.now() ? 'Expired' : 'Pending';
        return <div class="member" key={i.id}>
          <span><strong>{i.role === 'editor' ? 'Editor' : i.role === 'viewer' ? 'Viewer' : 'Owner'} invitation</strong>
            <small>Created by {i.sender || 'former member'} · {date(i.createdAt)}</small>
            <small>{i.usedAt ? 'Accepted ' + date(i.usedAt) : (state === 'Expired' ? 'Expired ' : 'Expires ') + date(i.expiresAt)}</small>
          </span>
          <span class={'state ' + state.toLowerCase()}>{state}</span>
          {state === 'Pending' && <button class="quiet danger" disabled={busy} onClick={() => {
            if (confirm('Revoke this invitation? The link will stop working.')) void run(async () => {
              await request('invites/' + encodeURIComponent(i.id), 'DELETE');
              setLink('');
            }, 'Invitation revoked.');
          }}>Revoke</button>}
        </div>;
      })}
      {more && <button class="quiet" disabled={busy} onClick={() => run(async () => {
        const batch = await request('invites?offset=' + invites.length);
        setInvites(invites.concat(batch.invites));
        setMore(batch.more);
      }, '', false)}>Older invitations</button>}
    </div>
  </section>;
}
