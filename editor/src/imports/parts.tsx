import type { ComponentChildren } from 'preact';
import { Button, Dialog } from '../ui/controls';
import type { Comments, JobRow, Lost, Menu, Note, Place } from './api';
import { count, linkTo, lostBecause, stateOf, toneOf } from './logic';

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

/**
 * What does not come over as it was. Each kind of it is folded, so that a long
 * list can be read from the top.
 */
export function Differences({ notes, lost, links, comments, menus }: {
  notes: Note[];
  lost: { total: number; list: Lost[] };
  links: { broken: number; list: { href: string; place: Pick<Place, 'title'> & Partial<Place> }[] };
  comments: Comments;
  menus: Menu[];
}) {
  return <>
    {notes.map((note) => <Fold key={note.kind + note.name + note.detail} title={note.count > 1 ? `${note.name || note.detail} (${note.count.toLocaleString()} times)` : note.name || note.detail}>
      {note.name && <p>{note.detail}</p>}
      {note.items.length > 0 && <ul class="import-list">{note.items.map((place, i) => <li key={i}><PlaceLink place={place} /></li>)}</ul>}
    </Fold>)}
    {links.broken > 0 && <Fold title={count(links.broken, 'link leads', 'links lead') + ' to nothing on this site'}>
      <p>They point at pages of the old site that are not part of the import. They stay as they are.</p>
      <ul class="import-list">{links.list.map((link, i) => <li key={i}><PlaceLink place={link.place} /><small>{link.href}</small></li>)}</ul>
      <More total={links.broken} shown={links.list.length} />
    </Fold>}
    {lost.total > 0 && <Fold title={count(lost.total, 'old address does', 'old addresses do') + ' not lead anywhere'}>
      <p>Whoever follows such a link gets the page that says nothing was found. A server in front of the site can redirect them.</p>
      <ul class="import-list">{lost.list.map((one) => <li key={one.address}><code>{one.address}</code><small>{lostBecause(one.reason)}</small></li>)}</ul>
      <More total={lost.total} shown={lost.list.length} />
    </Fold>}
    {comments.total > 0 && <Fold title={count(comments.total, 'comment stays', 'comments stay') + ' behind'}>
      <p>Gesso has no comments by visitors. Keep the export if you want to look at them again.</p>
    </Fold>}
    {menus.length > 0 && <Fold title={count(menus.length, 'menu') + ' to build again'}>
      <p>Build them under Navigation. These are their links with the new addresses.</p>
      {menus.map((menu) => <div key={menu.name}>
        <h3>{menu.name}</h3>
        <ul class="import-list">{menu.items.map((item, i) => <li key={i} style={{ paddingLeft: `${item.depth * 16}px` }}>
          <span>{item.label}</span><small>{item.href}</small>
        </li>)}</ul>
      </div>)}
    </Fold>}
  </>;
}
