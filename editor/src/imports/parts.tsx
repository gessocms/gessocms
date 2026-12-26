import type { ComponentChildren } from 'preact';
import { useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { Button, Dialog } from '../ui/controls';
import { deleteJob, type Comments, type JobRow, type Lost, type Menu, type Note, type Place } from './api';
import { count, linkTo, lostBecause, nameOf, stateOf, toneOf } from './logic';
import { Problem } from '../ui/loaded';
import { t } from '../words';

export const State = ({ job }: { job: Pick<JobRow, 'state' | 'is_undo'> }) =>
  <span class={'state ' + toneOf(job)}>{stateOf(job)}</span>;

export function Check({ on, change, disabled, children }: { on: boolean; change: (on: boolean) => void; disabled?: boolean; children: ComponentChildren }) {
  return <label class="check">
    <input type="checkbox" checked={on} disabled={disabled} onChange={(event) => change(event.currentTarget.checked)} />
    <span>{children}</span>
  </label>;
}

/** Ask before something that is hard to repair. */
export function Ask({ title, yes, danger, busy, act, close, children }: {
  title: string; yes: string; danger?: boolean; busy: boolean; act: () => void; close: () => void; children: ComponentChildren;
}) {
  return <Dialog title={title} class="import-dialog" onDismiss={() => { if (!busy) close(); }}>
    {children}
    <div class="settings-actions">
      <Button variant={danger ? 'danger' : 'primary'} disabled={busy} onClick={act}>{yes}</Button>
      <Button variant="ghost" disabled={busy} onClick={close}>{t('imports.parts.go_back')}</Button>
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
  return <Ask title={isNew ? t('imports.parts.throw_this_file_away') : t('imports.parts.remove_from_this_list')} yes={isNew ? t('imports.parts.throw_away') : t('imports.parts.remove')} danger busy={busy}
    act={() => void remove()} close={close}>
    <p><b>{job.source}</b></p>
    <p>{isNew ? t('imports.parts.nothing_was_imported_from_it')
      : job.state === 'undone' ? t('imports.parts.what_it_made_is_gone')
        : t('imports.parts.what_it_made_stays_on', { value: made ? ` (${made})` : '' })}</p>
    {error && <Problem>{error}</Problem>}
  </Ask>;
}

/** Something in the export, with a link once it is on the site. */
const PlaceLink = ({ place: { title, kind, id } }: { place: Pick<Place, 'title'> & Partial<Place> }) => {
  const href = linkTo(kind ?? null, id ?? null);
  return href ? <a href={href}>{title || t('imports.parts.untitled')}</a> : <span>{title || t('imports.parts.untitled')}</span>;
};

/** A part of a list that says how much is missing from it. */
export const More = ({ total, shown }: { total: number; shown: number }) =>
  total > shown ? <p>{t('imports.parts.and_more', { value: (total - shown).toLocaleString() })}</p> : null;

export function Fold({ title, children, open }: { title: string; children: ComponentChildren; open?: boolean }) {
  return <details class="import-fold" open={open}><summary>{title}</summary><div>{children}</div></details>;
}

/** Some places are named at once, more of them are folded. */
function Places({ of }: { of: Place[] }) {
  if (of.length > 3) {
    return <details><summary>{t('imports.parts.in_places', { count: of.length.toLocaleString() })}</summary>
      <ul class="import-list">{of.map((place, i) => <li key={i}><PlaceLink place={place} /></li>)}</ul></details>;
  }
  return of.length ? <p>{t('imports.parts.in')} {of.map((place, i) => <>{i > 0 && ', '}<PlaceLink place={place} /></>)}</p> : null;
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
      <h3>{nameOf(note)}{note.count > 1 && <span> {t('imports.parts.times', { count: note.count.toLocaleString() })}</span>}</h3>
      <p>{note.detail}</p>
      <Places of={note.items} />
    </li>)}</ul>}
    {links.broken > 0 && <Fold title={count(links.broken, t('imports.parts.link_leads_nowhere'), t('imports.parts.links_lead_nowhere'))}>
      <p>{t('imports.parts.they_point_at_pages_of')}</p>
      <ul class="import-list">{links.list.map((link, i) => <li key={i}><PlaceLink place={link.place} /><small>{link.href}</small></li>)}</ul>
      <More total={links.broken} shown={links.list.length} />
    </Fold>}
    {lost.total > 0 && <Fold title={count(lost.total, t('imports.parts.old_address_is_lost'), t('imports.parts.old_addresses_are_lost'))}>
      <p>{t('imports.parts.a_server_in_front_of')}</p>
      <ul class="import-list">{lost.list.map((one) => <li key={one.address}><code>{one.address}</code><small>{lostBecause(one.reason)}</small></li>)}</ul>
      <More total={lost.total} shown={lost.list.length} />
    </Fold>}
    {comments.total > 0 && <Fold title={count(comments.total, t('imports.parts.comment_stays_behind'), t('imports.parts.comments_stay_behind'))}>
      <p>{t('imports.parts.gesso_has_no_comments_by')}</p>
    </Fold>}
    {menus.length > 0 && <Fold title={count(menus.length, t('imports.parts.menu_of_the_old_site'), t('imports.parts.menus_of_the_old_site'))}>
      <p>{t('imports.parts.these_are_links_with_the', { value: menus.length === 1 ? t('imports.parts.its') : t('imports.parts.their') })}</p>
      {menus.map((menu) => <div key={menu.name}>
        <h3>{menu.name}</h3>
        <ul class="import-list">{menu.items.map((item, i) => <li key={i} style={{ paddingLeft: `${item.depth * 16}px` }}>
          <span>{item.label}</span><small>{item.href}</small>
        </li>)}</ul>
      </div>)}
    </Fold>}
  </>;
}
