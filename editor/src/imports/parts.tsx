import type { ComponentChildren } from 'preact';
import { useState } from 'preact/hooks';
import { messageOf } from '../api/request';
import { Button, Dialog } from '../ui/controls';
import { deleteJob, type Comments, type JobRow, type Lost, type Menu, type Note, type Place } from './api';
import { count, linkTo, lostBecause, nameOf, stateOf, toneOf } from './logic';

export const State = ({ job }: { job: Pick<JobRow, 'state' | 'is_undo'> }) =>
  <span class={'state ' + toneOf(job)}>{stateOf(job)}</span>;

/** Ask before something that is hard to repair. */
export function Ask({ title, yes, danger, busy, act, close, children }: {
  title: string; yes: string; danger?: boolean; busy: boolean; act: () => void; close: () => void; children: ComponentChildren;
}) {
  return <Dialog title={title} class="import-dialog" onDismiss={() => { if (!busy) close(); }}>
    {children}
    <div class="settings-actions">
      <Button variant={danger ? 'danger' : 'primary'} disabled={busy} onClick={act}>{yes}</Button>
      <Button variant="ghost" disabled={busy} onClick={close}>Go back</Button>
    </div>
  </Dialog>;
}

/** Ask before a job leaves the list, and delete it. */
export function Discard({ job, made, gone, close }: { job: JobRow; made?: string; gone: () => void; close: () => void }) {
  const [busy, wait] = useState(false);
  const [error, fail] = useState('');
  const isNew = job.started_at === null;
  async function remove() {
    wait(true);
    try {
      await deleteJob(job.id);
      gone();
    } catch (cause) {
      fail(messageOf(cause));
      wait(false);
    }
  }
  return <Ask title={isNew ? 'Throw this file away?' : 'Remove from this list?'} yes={isNew ? 'Throw away' : 'Remove'} danger busy={busy}
    act={() => void remove()} close={close}>
    <p><b>{job.source}</b></p>
    <p>{isNew ? 'Nothing was imported from it yet. To import it later, upload it again.'
      : job.state === 'undone' ? 'What it made is gone already. Its report goes too.'
        : `What it made stays on the site${made ? ` (${made})` : ''}. You can no longer take it back as a whole, and its report is gone.`}</p>
    {error && <p role="alert">{error}</p>}
  </Ask>;
}

/** Something in the export, with a link once it is on the site. */
const PlaceLink = ({ place: { title, kind, id } }: { place: Pick<Place, 'title'> & Partial<Place> }) => {
  const href = linkTo(kind ?? null, id ?? null);
  return href ? <a href={href}>{title || 'Untitled'}</a> : <span>{title || 'Untitled'}</span>;
};

/** A part of a list that says how much is missing from it. */
export const More = ({ total, shown }: { total: number; shown: number }) =>
  total > shown ? <p>And {(total - shown).toLocaleString()} more.</p> : null;

export function Fold({ title, children, open }: { title: string; children: ComponentChildren; open?: boolean }) {
  return <details class="import-fold" open={open}><summary>{title}</summary><div>{children}</div></details>;
}

/** Some places are named at once, more of them are folded. */
function Places({ of }: { of: Place[] }) {
  if (of.length > 3) {
    return <details><summary>In {of.length.toLocaleString()} places</summary>
      <ul class="import-list">{of.map((place, i) => <li key={i}><PlaceLink place={place} /></li>)}</ul></details>;
  }
  return of.length ? <p>In {of.map((place, i) => <>{i > 0 && ', '}<PlaceLink place={place} /></>)}</p> : null;
}

/** What does not come over as it was, the long lists of it folded. */
export function Differences({ notes, lost, links, comments, menus }: {
  notes: Note[];
  lost: { total: number; list: Lost[] };
  links: { broken: number; list: { href: string; place: Pick<Place, 'title'> & Partial<Place> }[] };
  comments: Comments;
  menus: Menu[];
}) {
  // Comments have a line of their own.
  const shown = notes.filter((note) => note.kind !== 'comments');
  return <>
    {shown.length > 0 && <ul class="import-notes">{shown.map((note) => <li key={note.kind + note.name + note.detail}>
      <h3>{nameOf(note)}{note.count > 1 && <span> {note.count.toLocaleString()} times</span>}</h3>
      <p>{note.detail}</p>
      <Places of={note.items} />
    </li>)}</ul>}
    {links.broken > 0 && <Fold title={count(links.broken, 'link leads', 'links lead') + ' to nothing on this site'}>
      <p>They point at pages of the old site that are not part of the import. They stay as they are.</p>
      <ul class="import-list">{links.list.map((link, i) => <li key={i}><PlaceLink place={link.place} /><small>{link.href}</small></li>)}</ul>
      <More total={links.broken} shown={links.list.length} />
    </Fold>}
    {lost.total > 0 && <Fold title={count(lost.total, 'old address does', 'old addresses do') + ' not lead to the new page'}>
      <p>A server in front of the site can redirect the ones this site cannot.</p>
      <ul class="import-list">{lost.list.map((one) => <li key={one.address}><code>{one.address}</code><small>{lostBecause(one.reason)}</small></li>)}</ul>
      <More total={lost.total} shown={lost.list.length} />
    </Fold>}
    {comments.total > 0 && <Fold title={count(comments.total, 'comment stays', 'comments stay') + ' behind'}>
      <p>Gesso has no comments by visitors. Keep the export if you want to look at them again.</p>
    </Fold>}
    {menus.length > 0 && <Fold title={count(menus.length, 'menu') + ' of the old site'}>
      <p>These are {menus.length === 1 ? 'its' : 'their'} links with the new addresses, in case you want to use them under Navigation.</p>
      {menus.map((menu) => <div key={menu.name}>
        <h3>{menu.name}</h3>
        <ul class="import-list">{menu.items.map((item, i) => <li key={i} style={{ paddingLeft: `${item.depth * 16}px` }}>
          <span>{item.label}</span><small>{item.href}</small>
        </li>)}</ul>
      </div>)}
    </Fold>}
  </>;
}
