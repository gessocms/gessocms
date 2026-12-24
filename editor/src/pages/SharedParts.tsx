import { useEffect, useMemo, useState } from 'preact/hooks';
import { messageOf, request } from '../api/request';
import { PagePreview } from '../canvas/PagePreview';
import { createPart, loadParts, loadUses, type SharedPart } from '../parts/parts';
import { can } from '../state/role';
import type { Node } from '../state/types';
import { Button, Dialog, Input, Select } from '../ui/controls';
import { LoadError, useLoaded } from '../ui/loaded';
import { useUnsaved } from '../ui/unsaved';
import type { Around, Data } from './Appearance';
import { pageName } from './pageName';
import { sections } from './sections';
import './shared-parts.css';

const BATCH = 12;
const editHref = (id: string) => `?page=${encodeURIComponent(id)}#design`;

type Place = '' | keyof Around;
const PLACES: [Place, string][] = [
  ['', 'Only where you add it'],
  ['header', 'At the top of every page'],
  ['footer', 'At the bottom of every page'],
];

const placeOf = (around: Around | undefined, id: string): Place =>
  around?.header.includes(id) ? 'header' : around?.footer.includes(id) ? 'footer' : '';

function putAt(around: Around | undefined, id: string, place: Place): Around {
  const without = (ids: string[] = []) => ids.filter((each) => each !== id);
  const next = { header: without(around?.header), footer: without(around?.footer) };
  if (place) next[place].push(id);
  return next;
}

/** Sections that are stored once and stand on several pages, or around every page. */
export function SharedParts({ siteId, writer, draft, change }: {
  siteId: string;
  writer: boolean;
  draft: Data;
  change: (draft: Data) => void;
}) {
  const { value: parts, error, reload } = useLoaded((signal) => loadParts(siteId, [], signal), [siteId]);
  const [adding, add] = useState(false);
  const [removing, remove] = useState<SharedPart>();
  return (
    <section class="shared-parts">
      <h1>Shared parts</h1>
      <p>A shared part stands on several pages. Edit it once, publish it, and every page shows the change. A page can still use its own words, link and picture in it.</p>
      {error && <LoadError retry={reload}>{'Could not load the shared parts. ' + error}</LoadError>}
      {!parts && !error && <p role="status">Loading shared parts…</p>}
      {parts?.length === 0 && (
        <p class="shared-empty">
          There are no shared parts yet. Make one from a section you already have, or select a section while you edit a page and choose “Make a shared part”.
        </p>
      )}
      {!!parts?.length && (
        <ul class="shared-list">
          {parts.map((part) => (
            <li key={part.id}>
              <div>
                <strong>{part.name}</strong>
                <small>{part.publishedAt === null ? 'Not published yet. Visitors do not see it.' : part.hasUnpublishedEdits ? 'Published, with changes that are not live yet' : 'Published'}</small>
                <Uses siteId={siteId} part={part} />
              </div>
              <Select aria-label={`Where “${part.name}” stands`} value={placeOf(draft.around, part.id)}
                onChange={(e) => change({ ...draft, around: putAt(draft.around, part.id, e.currentTarget.value as Place) })}>
                {PLACES.map(([place, label]) => <option key={place} value={place}>{label}</option>)}
              </Select>
              <a class="g-button g-button--secondary" href={editHref(part.id)} aria-label={`${writer ? 'Edit' : 'Open'} “${part.name}”`}>{writer ? 'Edit' : 'Open'}</a>
              {can('delete') && <Button variant="danger" aria-label={`Delete “${part.name}”`} onClick={() => remove(part)}>Delete</Button>}
            </li>
          ))}
        </ul>
      )}
      {parts && writer && <Button onClick={() => add(true)}>New shared part</Button>}
      {adding && <NewPart siteId={siteId} close={() => add(false)} />}
      {removing && <Delete part={removing} close={(gone) => (remove(undefined), gone && reload())} />}
    </section>
  );
}

/** Where a part stands. It is asked for when somebody wants to know. */
function Uses({ siteId, part }: { siteId: string; part: SharedPart }) {
  const [asked, ask] = useState(false);
  return (
    <details onToggle={(e) => e.currentTarget.open && ask(true)}>
      <summary>Where it is used</summary>
      {asked && <UsesOf siteId={siteId} id={part.id} />}
    </details>
  );
}

function UsesOf({ siteId, id }: { siteId: string; id: string }) {
  const { value, error, reload } = useLoaded((signal) => loadUses(siteId, id, signal), [siteId, id]);
  if (error) return <LoadError retry={reload}>{'Could not load this list. ' + error}</LoadError>;
  if (!value) return <p role="status">Loading…</p>;
  if (!value.length) return <p>Nowhere yet.</p>;
  return (
    <ul>
      {value.map((use) => (
        <li key={use.kind + use.id}>
          {use.kind === 'page' && !use.trashed ? <a href={`?page=${encodeURIComponent(use.id)}#design`}>{use.name}</a> : use.name}
          {!use.live && ', not live yet'}
          {!use.draft && ', only on the live page'}
        </li>
      ))}
    </ul>
  );
}

function Delete({ part, close }: { part: SharedPart; close: (gone: boolean) => void }) {
  const [busy, wait] = useState(false);
  const [problem, tell] = useState('');
  const submit = () => {
    wait(true);
    request(`/pages/${encodeURIComponent(part.id)}`, { method: 'DELETE' }).then(
      () => close(true),
      (cause) => (tell(messageOf(cause)), wait(false)),
    );
  };
  return (
    <Dialog title={`Delete “${part.name}”?`} onDismiss={() => close(false)}>
      <p>It moves to the trash, where you can bring it back.</p>
      {problem && <p role="alert">{problem}</p>}
      <div class="confirm-actions">
        <Button onClick={() => close(false)}>Cancel</Button>
        <Button variant="danger" disabled={busy} onClick={submit}>{busy ? 'Deleting…' : 'Delete'}</Button>
      </div>
    </Dialog>
  );
}

type Batch = { pages: { id: string; name: string; slug: string }[]; more: boolean };

/** A new part starts empty, or as a copy of a section that is on a page. */
function NewPart({ siteId, close }: { siteId: string; close: () => void }) {
  const [name, setName] = useState('');
  const [offset, move] = useState(0);
  const [source, setSource] = useState('');
  const [chosen, choose] = useState('');
  const [busy, wait] = useState(false);
  const [problem, tell] = useState('');
  const { mayClose, done } = useUnsaved(!!name.trim());
  const pages = useLoaded((signal) => request<Batch>(`/dashboard/pages?offset=${offset}`, { signal }), [offset]);
  const page = useLoaded(
    async (signal) => (source ? (await request<{ root: Node }>('/pages/' + encodeURIComponent(source), { signal })).root : null),
    [source],
  );
  const all = useMemo(() => (page.value ? sections(page.value) : []), [page.value]);
  const section = all.find(({ node }) => node.id === chosen);
  const alone = useMemo<Node | undefined>(() => section && { id: 'part', kind: 'page', props: {}, children: [section.node] }, [section]);
  useEffect(() => choose(''), [source]);
  const turn = (to: number) => {
    setSource('');
    move(to);
  };
  const dismiss = () => {
    if (!busy && mayClose()) close();
  };
  async function submit(e: Event) {
    e.preventDefault();
    wait(true);
    tell('');
    try {
      const id = await createPart(siteId, name.trim(), section?.node);
      done();
      location.assign(editHref(id));
    } catch (cause) {
      tell(messageOf(cause));
      wait(false);
    }
  }
  return (
    <Dialog title="New shared part" onDismiss={dismiss}>
      <form class="shared-new" onSubmit={submit}>
        <label>
          Name
          <Input maxLength={60} required value={name} placeholder="Call to action" disabled={busy} onInput={(e) => setName(e.currentTarget.value)} />
        </label>
        <p>It can start as a copy of a section you have. The page keeps its own.</p>
        {pages.error && <LoadError retry={pages.reload}>{'Could not load your pages. ' + pages.error}</LoadError>}
        <label>
          Page
          <Select value={source} disabled={!pages.value || busy} onChange={(e) => setSource(e.currentTarget.value)}>
            <option value="">{pages.value ? 'Start empty' : 'Loading pages…'}</option>
            {pages.value?.pages.map((each) => (
              <option key={each.id} value={each.id}>{pageName(each, pages.value!.pages, (p) => p.name)}</option>
            ))}
          </Select>
        </label>
        {(offset > 0 || pages.value?.more) && (
          <div class="ap-pages">
            <Button disabled={!offset} onClick={() => turn(offset - BATCH)}>Previous pages</Button>
            <Button disabled={!pages.value?.more} onClick={() => turn(offset + BATCH)}>More pages</Button>
          </div>
        )}
        {source && (
          <label>
            Section
            <Select value={chosen} disabled={!all.length || busy} onChange={(e) => choose(e.currentTarget.value)}>
              <option value="">{page.value ? (all.length ? 'Choose a section' : 'This page is empty') : 'Loading sections…'}</option>
              {all.map(({ node, name: title }) => <option key={node.id} value={node.id}>{title}</option>)}
            </Select>
          </label>
        )}
        {page.error && <LoadError retry={page.reload}>{'Could not load this page. ' + page.error}</LoadError>}
        {section && alone && (
          <div class="part-preview"><PagePreview key={chosen} pageId={source} root={alone} title={`Preview of ${section.name}`} part /></div>
        )}
        {problem && <p role="alert">{problem}</p>}
        <div class="confirm-actions">
          <Button disabled={busy} onClick={dismiss}>Cancel</Button>
          <Button variant="primary" type="submit" disabled={busy || !name.trim() || (!!source && !section)}>{busy ? 'Creating…' : 'Create and edit'}</Button>
        </div>
      </form>
    </Dialog>
  );
}
