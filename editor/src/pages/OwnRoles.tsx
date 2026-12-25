import { useEffect, useRef, useState } from 'preact/hooks';
import { request } from '../api/request';
import { Explained } from '../auth/api';
import { send } from '../auth/send';
import type { Collection } from '../collections/model';
import { Button, Close, Dialog, Input } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { Skeleton } from '../ui/kit';
import { LoadError, Problem, startAgain, useLoaded } from '../ui/loaded';
import { differs, useUnsaved } from '../ui/unsaved';
import { t } from '../words';
import { failed, loadRoles, type OwnRole, type Permitted, type Place, type Roles } from './roleChoice';
import './ownRoles.css';

/** What each permission is called, with a word on what it allows. */
const PERMISSIONS: Record<string, [name: string, what: string]> = {
  edit: [t('pages.OwnRoles.edit'), t('pages.OwnRoles.edit_what')],
  comment: [t('pages.OwnRoles.comment'), t('pages.OwnRoles.comment_what')],
  publish: [t('pages.OwnRoles.publish'), t('pages.OwnRoles.publish_what')],
  approve: [t('pages.OwnRoles.approve'), t('pages.OwnRoles.approve_what')],
  bypassApproval: [t('pages.OwnRoles.bypass'), t('pages.OwnRoles.bypass_what')],
  delete: [t('pages.OwnRoles.delete'), t('pages.OwnRoles.delete_what')],
  purge: [t('pages.OwnRoles.purge'), t('pages.OwnRoles.purge_what')],
  design: [t('pages.OwnRoles.design'), t('pages.OwnRoles.design_what')],
  manageAppearance: [t('pages.OwnRoles.look'), t('pages.OwnRoles.look_what')],
  manageSchema: [t('pages.OwnRoles.schema'), t('pages.OwnRoles.schema_what')],
  messages: [t('pages.OwnRoles.messages'), t('pages.OwnRoles.messages_what')],
  manageTeam: [t('pages.OwnRoles.team'), t('pages.OwnRoles.team_what')],
  manageSettings: [t('pages.OwnRoles.settings'), t('pages.OwnRoles.settings_what')],
};

/** What is held after a click: what it needs comes along, and what needs it goes with it. */
export function held(holds: string[], name: string, on: boolean, all: Permitted[]): string[] {
  const next = new Set(holds);
  const needs = (one: string) => all.find((p) => p.name === one)?.needs ?? [];
  const add = (one: string) => { next.add(one); needs(one).forEach((n) => next.has(n) || add(n)); };
  const drop = (one: string) => { next.delete(one); all.forEach((p) => p.needs.includes(one) && next.has(p.name) && drop(p.name)); };
  (on ? add : drop)(name);
  return all.filter((p) => next.has(p.name)).map((p) => p.name);
}

const keyOf = (place: Place) => JSON.stringify([place.kind, 'at' in place ? place.at : place.id]);

function called(place: Place, name: string | null | undefined): string {
  if (place.kind === 'folder') return place.at ? t('pages.OwnRoles.below', { at: '/' + place.at }) : t('pages.OwnRoles.every_page');
  if (name === undefined) return '…';
  const it = name ?? t('pages.OwnRoles.gone');
  if (place.kind === 'collection') return t('pages.OwnRoles.every_item', { name: it });
  return place.kind === 'page' ? t('pages.OwnRoles.one_page', { name: it }) : t('pages.OwnRoles.one_item', { name: it });
}

interface Hit { kind: 'page' | 'item'; id: string; title: string; collection_id?: string; path?: string }

/** Choose the parts of the site that somebody works on. */
export function Places({ value, change, disabled }: { value: Place[]; change: (places: Place[]) => void; disabled?: boolean }) {
  const [names, setNames] = useState<Record<string, string | null>>({});
  const [text, setText] = useState('');
  const [hits, setHits] = useState<Hit[]>();
  const [problem, setProblem] = useState('');
  const { value: site, error } = useLoaded(async (signal) => {
    const { sites } = await request<{ sites: { id: string }[] }>('/sites', { signal });
    const id = encodeURIComponent(sites[0].id);
    const { collections } = await request<{ collections: Collection[] }>(`/sites/${id}/collections`, { signal });
    return { id, collections };
  }, []);

  // Names of what was chosen before. What is added here brings its own.
  useEffect(() => {
    const unknown = value.filter((place) => place.kind !== 'folder' && !(keyOf(place) in names));
    if (!unknown.length) return;
    void send('/roles/places', 'POST', '', { places: unknown }).then(({ names: found }) => {
      if (Array.isArray(found)) setNames((now) => ({ ...now, ...Object.fromEntries(unknown.map((place, n) => [keyOf(place), found[n] ?? null])) }));
    }, () => {});
  }, [value]);

  useEffect(() => {
    if (!site || text.trim().length < 2) return setHits(undefined);
    const stop = new AbortController();
    const wait = setTimeout(() => {
      const query = new URLSearchParams({ q: text.trim(), in: 'pages,items', limit: '20' });
      request<{ hits: Hit[] }>(`/sites/${site.id}/find?${query}`, { signal: stop.signal })
        .then(({ hits }) => { setProblem(''); setHits(hits); }, (e) => stop.signal.aborted || setProblem(failed(e)));
    }, 200);
    return () => { clearTimeout(wait); stop.abort(); };
  }, [text, site]);

  const has = (place: Place) => value.some((one) => keyOf(one) === keyOf(place));
  const add = (place: Place, name?: string) => {
    if (name !== undefined) setNames((now) => ({ ...now, [keyOf(place)]: name }));
    if (!has(place)) change([...value, place]);
  };
  const drop = (place: Place) => change(value.filter((one) => keyOf(one) !== keyOf(place)));
  const adds = (place: Place, label: string, title: string) => (
    <Button key={label} disabled={disabled || has(place)} aria-label={`${label}: ${title}`} onClick={() => add(place, title)}>{label}</Button>
  );

  if (error) return <LoadError retry={startAgain}>{t('pages.OwnRoles.no_places')}</LoadError>;
  if (!site) return <Skeleton label={t('pages.OwnRoles.loading_places')} lines={3} />;
  return (
    <div class="places">
      <ul class="places-chosen" aria-label={t('pages.OwnRoles.chosen')}>
        {value.map((place) => {
          const name = called(place, names[keyOf(place)]);
          return <li key={keyOf(place)}><span>{name}</span><Close label={t('pages.OwnRoles.take_out', { name })} disabled={disabled} onClick={() => drop(place)} /></li>;
        })}
        {!value.length && <li class="muted">{t('pages.OwnRoles.none_yet')}</li>}
      </ul>
      {!!site.collections.length && <fieldset>
        <legend>{t('pages.OwnRoles.whole_collections')}</legend>
        {site.collections.map(({ id, name }) => {
          const place: Place = { kind: 'collection', id };
          return <label class="access-choice" key={id}>
            <input type="checkbox" checked={has(place)} disabled={disabled} onChange={(e) => (e.currentTarget.checked ? add(place, name) : drop(place))} /> {name}
          </label>;
        })}
      </fieldset>}
      <label class="rule-field wide"><span>{t('pages.OwnRoles.search')}</span>
        <Input type="search" value={text} disabled={disabled} onInput={(e) => setText(e.currentTarget.value)} /></label>
      {problem && <Problem>{problem}</Problem>}
      <div aria-live="polite">{hits && !hits.length && <p>{t('pages.OwnRoles.nothing_found')}</p>}</div>
      {!!hits?.length && <ul class="places-found">
        {hits.map(({ kind, id, title, path, collection_id }) => <li key={id}>
          <span>{title}{path && <small>{path}</small>}</span>
          {kind === 'item' ? adds({ kind, id, collection: collection_id ?? '' }, t('pages.OwnRoles.add_item'), title) : <>
            {adds({ kind, id }, t('pages.OwnRoles.add_page'), title)}
            {path !== undefined && adds({ kind: 'folder', at: path.replace(/^\/|\/$/g, '') }, path === '/' ? t('pages.OwnRoles.add_all') : t('pages.OwnRoles.add_below'), title)}
          </>}
        </li>)}
      </ul>}
    </div>
  );
}

/** Where one person, or everybody of a group, works. `save` says what went wrong. */
export function PlacesDialog({ title, places, save, close }: {
  title: string; places: Place[]; save: (places: Place[]) => Promise<void> | void; close: () => void;
}) {
  const [value, setValue] = useState(places);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState('');
  const { mayClose, done } = useUnsaved(differs(value, places));
  return <Dialog title={title} class="own-role" onDismiss={() => { if (mayClose()) close(); }}>
    <p>{t('pages.OwnRoles.only_there')}</p>
    <Places value={value} change={setValue} disabled={busy} />
    {problem && <Problem>{problem}</Problem>}
    <div class="confirm-actions">
      <Button disabled={busy} onClick={() => { if (mayClose()) close(); }}>{t('pages.OwnRoles.cancel')}</Button>
      <Button variant="primary" disabled={busy || !value.length} onClick={async () => {
        setBusy(true);
        setProblem('');
        try {
          await save(value);
          done();
          close();
        } catch (e) {
          setProblem(e instanceof Explained ? e.message : failed(e));
          setBusy(false);
        }
      }}>{t('pages.OwnRoles.save')}</Button>
    </div>
  </Dialog>;
}

const NEW = { name: '', holds: ['edit'], reach: 'everywhere' as OwnRole['reach'], places: [] as Place[] };

function RoleDialog({ role, all, saved, close }: { role?: OwnRole; all: Permitted[]; saved: (said: string) => void; close: () => void }) {
  const [start] = useState(() => (role ? { name: role.name, holds: role.holds, reach: role.reach, places: role.places } : NEW));
  const [draft, setDraft] = useState(start);
  const [busy, setBusy] = useState(false);
  const errors = useFieldErrors();
  const { mayClose, done } = useUnsaved(differs(draft, start));
  const set = (more: Partial<typeof start>) => { setDraft({ ...draft, ...more }); errors.clear(); };
  const limited = draft.reach !== 'everywhere';
  const whole = all.filter((one) => one.wholeSite && draft.holds.includes(one.name));
  const dismiss = () => { if (mayClose()) close(); };

  const reach = (value: OwnRole['reach'], label: string, hint: string) => <label class="access-choice">
    <input type="radio" name="reach" checked={draft.reach === value} disabled={busy} onChange={() => set({
      reach: value,
      holds: value === 'everywhere' ? draft.holds : whole.reduce((now, one) => held(now, one.name, false, all), draft.holds),
    })} />
    <span>{label}<small>{hint}</small></span>
  </label>;

  return <Dialog title={role ? t('pages.OwnRoles.change_role', { name: role.name }) : t('pages.OwnRoles.new_role')} class="own-role" onDismiss={dismiss}>
    <form onSubmit={async (e) => {
      e.preventDefault();
      setBusy(true);
      errors.clear();
      try {
        const body = { ...draft, places: draft.reach === 'places' ? draft.places : [] };
        await send(role ? '/roles/' + encodeURIComponent(role.id) : '/roles', role ? 'PUT' : 'POST', t('pages.roleChoice.failed'), body);
        done();
        saved(t('pages.OwnRoles.saved', { name: draft.name }));
      } catch (cause) {
        errors.fail(cause);
        setBusy(false);
      }
    }}>
      <label class="rule-field wide"><span>{t('pages.OwnRoles.name')}</span>
        <Input value={draft.name} required maxLength={60} disabled={busy} onInput={(e) => set({ name: e.currentTarget.value })} {...errors.at('name')} />
        {errors.note('name')}</label>
      <fieldset>
        <legend>{t('pages.OwnRoles.where')}</legend>
        {reach('everywhere', t('pages.OwnRoles.everywhere'), t('pages.OwnRoles.everywhere_what'))}
        {reach('person', t('pages.OwnRoles.each'), t('pages.OwnRoles.each_what'))}
        {reach('places', t('pages.OwnRoles.fixed'), t('pages.OwnRoles.fixed_what'))}
        {draft.reach === 'places' && <Places value={draft.places} change={(places) => set({ places })} disabled={busy} />}
        {errors.note('places')}
      </fieldset>
      <fieldset>
        <legend>{t('pages.OwnRoles.may')}</legend>
        <p class="muted">{t('pages.OwnRoles.always_read')}{limited && ' ' + t('pages.OwnRoles.not_limited')}</p>
        {all.map(({ name, wholeSite }) => <label class="access-choice" key={name}>
          <input type="checkbox" checked={draft.holds.includes(name)} disabled={busy || (limited && wholeSite)}
            onChange={(e) => set({ holds: held(draft.holds, name, e.currentTarget.checked, all) })} />
          <span>{PERMISSIONS[name]?.[0] ?? name}<small>{PERMISSIONS[name]?.[1]}</small></span>
        </label>)}
        {errors.note('holds')}
      </fieldset>
      {errors.rest()}
      {role && role.people > 0 && <p>{t('pages.OwnRoles.changes_for', { count: role.people })}</p>}
      <div class="confirm-actions">
        <Button disabled={busy} onClick={dismiss}>{t('pages.OwnRoles.cancel')}</Button>
        <Button type="submit" variant="primary" disabled={busy}>{t('pages.OwnRoles.save')}</Button>
      </div>
    </form>
  </Dialog>;
}

/** The roles of the site, for owners. */
export function OwnRoles({ changed }: { changed: (roles: Roles) => void }) {
  const [all, setAll] = useState<Roles>();
  const [open, setOpen] = useState<OwnRole | 'new'>();
  const [gone, setGone] = useState<OwnRole>();
  const [notice, setNotice] = useState('');
  const [error, setError] = useState('');
  const add = useRef<HTMLButtonElement>(null);
  const refresh = async (said = '') => {
    setError('');
    setNotice(said);
    try {
      const now = await loadRoles();
      setAll(now);
      changed(now);
    } catch (e) {
      setError(failed(e));
    }
  };
  useEffect(() => void refresh(), []);

  return <fieldset class="access-policy">
    <legend>{t('pages.OwnRoles.title')}</legend>
    <p>{t('pages.OwnRoles.intro')}</p>
    {!all ? (error ? <LoadError retry={() => void refresh()}>{t('pages.roleChoice.not_loaded')}</LoadError> : <Skeleton label={t('pages.OwnRoles.loading')} lines={2} />) : <>
      {all.roles.map((role) => <div class="member" key={role.id}>
        <span><strong>{role.name}</strong><small>{[
          role.reach === 'everywhere' ? t('pages.roleChoice.everywhere') : t('pages.roleChoice.a_part'),
          ...role.holds.map((name) => PERMISSIONS[name]?.[0] ?? name),
        ].join(' · ')}</small>
          <small>{t('pages.OwnRoles.people', { count: role.people })}</small></span>
        <Button aria-label={t('pages.OwnRoles.change_role', { name: role.name })} onClick={() => { setNotice(''); setOpen(role); }}>{t('pages.OwnRoles.change')}</Button>
        <Button variant="danger" aria-label={t('pages.OwnRoles.delete_role', { name: role.name })} onClick={() => { setNotice(''); setGone(role); }}>{t('pages.OwnRoles.delete')}</Button>
      </div>)}
      <p><Button ref={add} onClick={() => { setNotice(''); setOpen('new'); }}>{t('pages.OwnRoles.new_role')}</Button></p>
    </>}
    {notice && <p role="status">{notice}</p>}
    {all && error && <Problem>{error}</Problem>}
    {open && all && <RoleDialog role={open === 'new' ? undefined : open} all={all.permissions} close={() => setOpen(undefined)}
      saved={(said) => { setOpen(undefined); void refresh(said); }} />}
    {gone && <Dialog title={t('pages.OwnRoles.delete_role', { name: gone.name })} onDismiss={() => setGone(undefined)}>
      <p>{gone.people ? t('pages.OwnRoles.still_used', { count: gone.people }) : t('pages.OwnRoles.gone_for_good')}</p>
      <div class="confirm-actions">
        <Button onClick={() => setGone(undefined)}>{t('pages.OwnRoles.cancel')}</Button>
        {!gone.people && <Button variant="danger" onClick={async () => {
          setGone(undefined);
          try {
            await send('/roles/' + encodeURIComponent(gone.id), 'DELETE', t('pages.roleChoice.failed'));
            await refresh(t('pages.OwnRoles.deleted', { name: gone.name }));
          } catch (e) {
            setError(failed(e));
          }
        }}>{t('pages.OwnRoles.delete')}</Button>}
      </div>
    </Dialog>}
  </fieldset>;
}
