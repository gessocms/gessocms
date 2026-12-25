import { useEffect, useMemo, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { request } from '../api/request';
import { PagePreview } from '../canvas/PagePreview';
import { createPart, type SharedPart } from '../parts/parts';
import { listParts, loadUses, usedOn, type PartUse } from '../parts/uses';
import { besideIt, stateLine, tone } from '../publish/standing';
import { can } from '../state/role';
import type { Node } from '../state/types';
import { Button, Dialog, Input, Select } from '../ui/controls';
import { Empty, Skeleton } from '../ui/kit';
import { LoadError, Problem, useLoaded } from '../ui/loaded';
import { useUnsaved } from '../ui/unsaved';
import type { Around, Data } from './Appearance';
import { pageName } from './pageName';
import { sections } from './sections';
import './shared-parts.css';
import { Icon, MORE } from '../collections/Icon';
import { Menu } from '../ui/Menu';
import { t } from '../words';

const BATCH = 12;
const editHref = (id: string) => `?page=${encodeURIComponent(id)}#design`;

type Place = '' | keyof Around;
const PLACES: [Place, string][] = [
  ['', t('pages.SharedParts.only_where_you_add_it')],
  ['header', t('pages.SharedParts.at_the_top_of_every')],
  ['footer', t('pages.SharedParts.at_the_bottom_of_every')],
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
  const { value: parts, error, reload } = useLoaded((signal) => listParts(siteId, signal), [siteId]);
  const [adding, add] = useState(false);
  const [removing, remove] = useState<SharedPart>();
  return (
    <section class="shared-parts">
      {error && <LoadError retry={reload}>{t('pages.SharedParts.could_not_load_the_shared')}</LoadError>}
      {!parts && !error && <Skeleton rows label={t('pages.SharedParts.loading_shared_parts')} />}
      {parts?.length === 0 && (
        <Empty title={t('pages.SharedParts.no_shared_parts_yet')} action={writer && can('design') && <Button variant="primary" onClick={() => add(true)}>{t('pages.SharedParts.new_shared_part')}</Button>}>
          {t('pages.SharedParts.there_are_no_shared_parts')}
        </Empty>
      )}
      {!!parts?.length && (
        <ul class="shared-list">
          {parts.map((part) => (
            <li key={part.id}>
              <div>
                <strong>{part.name}</strong>
                <span class={'state ' + tone(part.standing)}>{stateLine(part.standing)}</span>
                {besideIt(part.standing).map((label) => <span class="state beside" key={label}>{label}</span>)}
                <Uses siteId={siteId} part={part} />
              </div>
              <Select aria-label={t('pages.SharedParts.where_stands', { name: part.name })} value={placeOf(draft.around, part.id)}
                onChange={(e) => change({ ...draft, around: putAt(draft.around, part.id, e.currentTarget.value as Place) })}>
                {PLACES.map(([place, label]) => <option key={place} value={place}>{label}</option>)}
              </Select>
              <a class="g-button g-button--secondary" href={editHref(part.id)} aria-label={`${writer ? t('pages.SharedParts.edit') : t('pages.SharedParts.open')} “${part.name}”`}>{writer ? t('pages.SharedParts.edit') : t('pages.SharedParts.open')}</a>
              {((writer && can('design')) || can('delete')) && <Menu variant="ghost" class="g-close" aria-label={t('collections.ItemList.more_for', { name: part.name })} label={<Icon path={MORE} size={18} />}>
                {writer && can('design') && <button type="button" onClick={() => void rename(part).then((done) => done && reload(), () => {})}>{t('pages.SharedParts.rename_2')}</button>}
                {can('delete') && <button type="button" class="danger" onClick={() => remove(part)}>{t('pages.SharedParts.delete_2')}</button>}
              </Menu>}
            </li>
          ))}
        </ul>
      )}
      {!!parts?.length && writer && can('design') && <Button onClick={() => add(true)}>{t('pages.SharedParts.new_shared_part')}</Button>}
      {adding && <NewPart siteId={siteId} close={() => add(false)} />}
      {removing && <Delete siteId={siteId} part={removing} close={(gone) => (remove(undefined), gone && reload())} />}
    </section>
  );
}

async function rename({ id, name }: SharedPart) {
  const url = './pageAddress.js';
  const { renamePage }: typeof import('./PageAddress') = import.meta.env.DEV ? await import('./PageAddress') : await import(/* @vite-ignore */ url);
  return renamePage({ id, name, slug: null });
}

/** How it looks and where it stands. Asked for when somebody wants to know. */
function Uses({ siteId, part }: { siteId: string; part: SharedPart }) {
  const [asked, ask] = useState(false);
  return (
    <details onToggle={(e) => e.currentTarget.open && ask(true)}>
      <summary>{part.used ? usedOn(part.used) : t('pages.SharedParts.where_it_is_used')}</summary>
      {asked && <><Drawn part={part} /><UsesOf siteId={siteId} id={part.id} /></>}
    </details>
  );
}

function UsesOf({ siteId, id }: { siteId: string; id: string }) {
  const { value, error, reload } = useLoaded((signal) => loadUses(siteId, id, signal), [siteId, id]);
  if (error) return <LoadError retry={reload}>{t('pages.SharedParts.could_not_load_this_list')}</LoadError>;
  if (!value) return <Skeleton label={t('pages.SharedParts.loading')} />;
  if (!value.length) return <p>{t('pages.SharedParts.nowhere_yet')}</p>;
  return <Places places={value} />;
}

function Places({ places }: { places: PartUse[] }) {
  return (
    <ul>
      {places.map((use) => (
        <li key={use.kind + use.id}>
          {use.kind === 'page' && !use.trashed ? <a href={`?page=${encodeURIComponent(use.id)}#design`}>{use.name}</a> : use.name}
          {!use.live && t('pages.SharedParts.not_live_yet')}
          {!use.draft && t('pages.SharedParts.only_on_the_live_page')}
        </li>
      ))}
    </ul>
  );
}

function Drawn({ part }: { part: SharedPart }) {
  const { value, error, reload } = useLoaded(async (signal) => (await request<{ root: Node }>('/pages/' + encodeURIComponent(part.id), { signal })).root, [part.id, part.revision]);
  if (error) return <LoadError retry={reload}>{t('pages.SharedParts.could_not_load_this_shared')}</LoadError>;
  if (!value) return <Skeleton label={t('pages.SharedParts.loading')} />;
  if (!value.children.length) return <p>{t('pages.SharedParts.it_is_empty_edit_it')}</p>;
  return <div class="part-preview"><PagePreview pageId={part.id} root={value} title={t('pages.SharedParts.preview_of', { name: part.name })} part inert closed={!!part.standing.unreadBy} /></div>;
}

function Delete({ siteId, part, close }: { siteId: string; part: SharedPart; close: (gone: boolean) => void }) {
  const uses = useLoaded((signal) => loadUses(siteId, part.id, signal), [part.id]);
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
    <Dialog title={t('pages.SharedParts.delete_3', { name: part.name })} onDismiss={() => close(false)}>
      {uses.error && <LoadError retry={uses.reload}>{t('pages.SharedParts.could_not_load_this_list')}</LoadError>}
      {!uses.value && !uses.error && <Skeleton label={t('pages.SharedParts.loading')} />}
      {!!uses.value?.length && <>
        <p>{t('pages.SharedParts.these_still_show_it_take')}</p>
        <Places places={uses.value} />
      </>}
      {uses.value?.length === 0 && <p>{t('pages.SharedParts.it_moves_to_the_trash')}</p>}
      {problem && <Problem>{problem}</Problem>}
      <div class="confirm-actions">
        <Button onClick={() => close(false)}>{t('pages.SharedParts.cancel')}</Button>
        <Button variant="danger" disabled={busy || uses.value?.length !== 0} onClick={submit}>{busy ? t('pages.SharedParts.deleting') : t('pages.SharedParts.delete_2')}</Button>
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
    <Dialog title={t('pages.SharedParts.new_shared_part')} onDismiss={dismiss}>
      <form class="shared-new" onSubmit={submit}>
        <label>
          {t('pages.SharedParts.name')}
          <Input maxLength={60} required value={name} placeholder={t('pages.SharedParts.call_to_action')} disabled={busy} onInput={(e) => setName(e.currentTarget.value)} />
        </label>
        <p>{t('pages.SharedParts.it_can_start_as_a')}</p>
        {pages.error && <LoadError retry={pages.reload}>{t('pages.SharedParts.could_not_load_your_pages')}</LoadError>}
        <label>
          {t('pages.SharedParts.page')}
          <Select value={source} disabled={!pages.value || busy} onChange={(e) => setSource(e.currentTarget.value)}>
            <option value="">{pages.value ? t('pages.SharedParts.start_empty') : t('pages.SharedParts.loading_pages')}</option>
            {pages.value?.pages.map((each) => (
              <option key={each.id} value={each.id}>{pageName(each, pages.value!.pages, (p) => p.name)}</option>
            ))}
          </Select>
        </label>
        {(offset > 0 || pages.value?.more) && (
          <div class="ap-pages">
            <Button disabled={!offset} onClick={() => turn(offset - BATCH)}>{t('pages.SharedParts.previous_pages')}</Button>
            <Button disabled={!pages.value?.more} onClick={() => turn(offset + BATCH)}>{t('pages.SharedParts.more_pages')}</Button>
          </div>
        )}
        {source && (
          <label>
            {t('pages.SharedParts.section')}
            <Select value={chosen} disabled={!all.length || busy} onChange={(e) => choose(e.currentTarget.value)}>
              <option value="">{page.value ? (all.length ? t('pages.SharedParts.choose_a_section') : t('pages.SharedParts.this_page_is_empty')) : t('pages.SharedParts.loading_sections')}</option>
              {all.map(({ node, name: title }) => <option key={node.id} value={node.id}>{title}</option>)}
            </Select>
          </label>
        )}
        {page.error && <LoadError retry={page.reload}>{t('pages.SharedParts.could_not_load_this_page')}</LoadError>}
        {section && alone && (
          <div class="part-preview"><PagePreview key={chosen} pageId={source} root={alone} title={t('pages.SharedParts.preview_of', { name: section.name })} part /></div>
        )}
        {problem && <Problem>{problem}</Problem>}
        <div class="confirm-actions">
          <Button disabled={busy} onClick={dismiss}>{t('pages.SharedParts.cancel')}</Button>
          <Button variant="primary" type="submit" disabled={busy || !name.trim() || (!!source && !section)}>{busy ? t('pages.SharedParts.creating') : t('pages.SharedParts.create_and_edit')}</Button>
        </div>
      </form>
    </Dialog>
  );
}
