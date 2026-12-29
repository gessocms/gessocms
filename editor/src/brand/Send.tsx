import { zoneText } from '../collections/zones';
import { useEffect, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { Button, Input } from '../ui/controls';
import { momentIn } from '../ui/time';
import { languageName } from '../pages/siteLanguages';
import { useFieldErrors } from '../ui/fieldErrors';
import { Badge, Empty, Skeleton } from '../ui/kit';
import { LoadError, Problem, useLoaded } from '../ui/loaded';
import { Screen } from '../ui/Screen';
import { t } from '../words';
import { EVERYWHERE, reached, type Audience, type Brand, type Checked, type Group, type Location, type Shared } from './api';
import { inBraces, kindOf, titleOf } from './names';
import { Reach } from './Reach';
import type { SharedAnswer } from './Shared';

const STATES: Record<string, string> = { new: t('brand.Send.new'), changed: t('brand.Send.changed'), same: t('brand.Send.as_it_was_sent'), gone: t('brand.Send.goes_away') };

/** One change: what, where and when. What it means is said before it is sent. */
export function Send({ api, back, sent }: { api: Brand; back: () => void; sent: () => void }) {
  const loaded = useLoaded(async (signal) => {
    const [{ shared }, table] = await Promise.all([
      api.get<SharedAnswer>('/shared', signal),
      api.get<{ locations: Location[]; groups: Group[] }>('/locations', signal),
    ]);
    return { shared, ...table };
  }, [api.base]);
  const { value } = loaded;
  return <Screen class="settings-screen brand" title={t('brand.Send.send_a_change')} back={{ label: t('pages.menu.locations'), onClick: back }}>
    {loaded.error && !value ? <LoadError retry={loaded.reload}>{loaded.error}</LoadError>
      : !value ? <Skeleton rows label={t('brand.Send.looking_for_what_changed')} />
      : !value.shared.length ? <Empty title={t('brand.Send.nothing_is_shared_yet')}>{t('brand.Send.choose_under_shared_what_locations')}</Empty>
      : <Form api={api} {...value} sent={sent} />}
  </Screen>;
}

/** The address that goes with a text such as `Call {phone}`. */
const addressFor = ({ text, href }: { text: string; href: string }) => href.replace(/:.*/, ':') + (/\{[^{}]+\}/.exec(text)?.[0] ?? '');

function Form({ api, shared, locations, groups, sent }: { api: Brand; shared: Shared[]; locations: Location[]; groups: Group[]; sent: () => void }) {
  const changed = shared.filter(({ state }) => state !== 'same');
  const [things, setThings] = useState(changed.map(({ id }) => id));
  const [more, setMore] = useState(!changed.length);
  const [reach, setReach] = useState<Audience>(EVERYWHERE);
  const [said, say] = useState(true);
  const [replaces, setReplaces] = useState(false);
  const [title, setTitle] = useState('');
  const [when, setWhen] = useState({ starts: '', ends: '' });
  const [checked, setChecked] = useState<Checked>();
  const [problem, setProblem] = useState('');
  const [busy, setBusy] = useState(false);
  const errors = useFieldErrors();
  const body = { title, things, reach, starts: when.starts || null, ends: when.ends || null, replaces: replaces ? things : [] };
  const asks = JSON.stringify([things, reach, when.starts]);
  const [round, again] = useState(0);
  useEffect(() => {
    if (!things.length) return setChecked(undefined);
    let live = true;
    const wait = setTimeout(() => {
      api.post<Checked>('/changes/check', { things, reach, starts: when.starts || null }).then(
        (found) => { if (live) { setChecked(found); setProblem(''); } },
        (cause) => { if (live) setProblem(messageOf(cause)); },
      );
    }, 200);
    return () => { live = false; clearTimeout(wait); };
  }, [asks, round]);

  const present = locations.filter(({ state }) => state !== 'left');
  const count = reached(reach, present, groups).length;
  const shown = more ? shared : changed;
  const named = checked?.locations ?? [];
  const missing = named.filter((one) => one.missing.length);
  const own = named.filter((one) => one.own.length);
  const places = named.filter((one) => one.places.length);
  const along = checked?.things.filter((one) => one.along) ?? [];
  const others = checked?.things.filter((one) => one.by?.length) ?? [];
  const review = checked?.things.filter((one) => one.review) ?? [];
  const samples = checked?.samples ?? [];
  const links = checked?.links ?? [];
  const clocks = checked?.clocks ?? [];
  /** A clock that nobody set is the one of no place. */
  const unset = clocks.filter(({ zone }) => zone === 'UTC');
  const editor = ({ id, kind }: { id: string; kind?: string }) => (kind === 'entry' ? '?item=' : '?page=') + encodeURIComponent(id);
  const kindIn = (id: string) => checked?.things.find((one) => one.id === id)?.kind;
  const list = (all: { name: string }[]) => (all.length > 6 ? t('brand.names.and_more', { names: all.slice(0, 5).map(({ name }) => name).join(', '), count: all.length - 5 }) : all.map(({ name }) => name).join(', '));
  // Three that differ: the first, the last and one in the middle.
  const some = named.length > 3 ? [named[0], named[named.length >> 1], named[named.length - 1]] : named;
  const seen = checked?.things.find((one) => one.kind === 'page' && one.state !== 'gone') ?? checked?.things.find((one) => one.kind === 'entry' && one.state !== 'gone');
  const view = (location: string) => `/api/editor${api.base}/preview/${location}/${seen!.kind}/${seen!.id}`;

  return <form class="brand-send" onSubmit={async (event) => {
    event.preventDefault();
    setBusy(true);
    try {
      await api.post('/changes', { ...body, seen: Object.fromEntries((checked?.things ?? []).flatMap((one) => (one.seen ? [[one.id, one.seen]] : []))) });
      sent();
    } catch (cause) {
      errors.fail(cause);
      setBusy(false);
      // Something moved since, so it is shown once more.
      again((n) => n + 1);
    }
  }}>
    <div class="settings-card"><fieldset class="brand-what"><legend>{t('brand.Send.what')}</legend>
      {!changed.length && <p>{t('brand.Send.nothing_changed_since_the_last')}</p>}
      {shown.map((one) => <label class="check" key={one.id}>
        <input type="checkbox" checked={things.includes(one.id)} disabled={busy} onChange={(e) => setThings(e.currentTarget.checked ? [...things, one.id] : things.filter((id) => id !== one.id))} />
        <span>{titleOf(one)} <small>{kindOf(one.kind)}{one.lang && ` · ${languageName(one.lang)}`} · {STATES[one.state]}</small></span>
      </label>)}
      {!more && shared.length > changed.length && <Button variant="ghost" onClick={() => setMore(true)}>{t('brand.Send.show_what_did_not_change')}</Button>}
      {errors.note('things')}
      {!!along.length && <p class="settings-note">{t('brand.Send.goes_along_because_it_is', { along: along.map(titleOf).join(', ') })}</p>}
    </fieldset></div>

    <div class="settings-card">
      <Reach label={t('locations.ChangeForm.where')} value={reach} change={(next, whole) => { setReach(next); say(whole); }} locations={present} groups={groups} disabled={busy} />
      <details>
        <summary>{t('brand.Send.name_and_time')}</summary>
        <div class="settings-fields">
          <label>{t('locations.ChangeForm.name')}<Input maxLength={200} value={title} disabled={busy} onInput={(e) => setTitle(e.currentTarget.value)} {...errors.at('title')} />{errors.note('title')}</label>
          <label>{t('locations.ChangeForm.from')}<Input type="datetime-local" value={when.starts} disabled={busy} onInput={(e) => setWhen({ ...when, starts: e.currentTarget.value })} {...errors.at('starts')} />{errors.note('starts')}</label>
          <label>{t('locations.ChangeForm.until')}<Input type="datetime-local" value={when.ends} disabled={busy} onInput={(e) => setWhen({ ...when, ends: e.currentTarget.value })} {...errors.at('ends')} />{errors.note('ends')}</label>
        </div>
        <small>{t('brand.Send.by_the_clock_of_each')}</small>
      </details>
    </div>

    <div class="settings-card" aria-live="polite">
      <h2>{t('brand.Send.before_it_goes_out')}</h2>
      {problem && <Problem>{problem}</Problem>}
      {!checked && !problem && <p>{things.length ? t('brand.Send.looking_at_each_location') : t('brand.Send.choose_something_to_send')}</p>}
      {checked && <ul class="brand-notes">
        <li><Badge tone="plain">{t('brand.Send.at', { count })}</Badge></li>
        {!!others.length && <li><Badge tone="warn">{t('brand.Send.others')}</Badge> {others.map((one, n) => <span key={one.id}>{n > 0 && '; '}<a href={editor(one)} target="_blank" rel="noopener">{titleOf(one)}</a>: {one.by!.join(', ')}</span>)}. {t('brand.Send.others_help')}</li>}
        {!!review.length && <li><Badge tone="bad">{t('brand.Send.review')}</Badge> {review.map(titleOf).join(', ')}</li>}
        {!!samples.length && <li><Badge tone="warn">{t('brand.Send.samples')}</Badge> {samples.slice(0, 5).map((one, n) => <span key={n}>{n > 0 && '; '}“{one.text}” (<a href={editor({ id: one.id, kind: kindIn(one.id) })} target="_blank" rel="noopener">{one.title}</a>)</span>)}{samples.length > 5 && ' …'}</li>}
        {links.map((one, n) => <li key={n}><Badge tone="warn">{t('brand.Send.link')}</Badge> {t('brand.Send.link_help', { text: one.text, href: one.href, title: one.title, address: addressFor(one) })}</li>)}
        {when.starts && clocks.length > 0 && <li><Badge tone="plan">{t('brand.Send.begins')}</Badge> {clocks.slice(0, 6).map((one, n) => <span key={one.zone}>{n > 0 && '; '}{one.at ? momentIn(one.zone)(one.at) : when.starts.replace('T', ' ')} {zoneText(one.zone)} ({one.count > one.names.length ? t('brand.names.and_more', { names: one.names.join(', '), count: one.count - one.names.length }) : one.names.join(', ')})</span>)}{clocks.length > 6 && ' …'}
          {unset.length > 0 && <p>{t('brand.Send.no_clock', { names: unset.flatMap(({ names }) => names).slice(0, 5).join(', ') })}</p>}</li>}
        {!!missing.length && <li><Badge tone="bad">{t('brand.Send.value_missing')}</Badge> {t('brand.Send.is_empty_there_what_needs', { missing: list(missing), value: inBraces([...new Set(missing.flatMap((one) => one.missing))]) })}</li>}
        {!!checked.unknown.length && <li><Badge tone="warn">{t('brand.Send.not_a_value')}</Badge> {t('brand.Send.is_shown_as_it_is', { unknown: inBraces(checked.unknown) })}</li>}
        {!!places.length && <li><Badge tone="warn">{t('brand.Send.a_place_goes_away')}</Badge> {t('brand.Send.what_stands_there_is_kept', { places: list(places), flatMap: places.flatMap((one) => one.places).slice(0, 5).join(', ') })}</li>}
        {!!own.length && <li><Badge tone="warn">{t('brand.Send.own_version')}</Badge> {t('brand.Send.own', { count: own.length })} {list(own)}
          <div class="brand-choice">
            <label class="check"><input type="radio" name="own" checked={!replaces} disabled={busy} onChange={() => setReplaces(false)} /> {t('locations.ChangeForm.keep')}</label>
            <label class="check"><input type="radio" name="own" checked={replaces} disabled={busy} onChange={() => setReplaces(true)} /> {t('locations.ChangeForm.replace')}</label>
          </div>
        </li>}
        {named.some((one) => one.silent) && <li><Badge>{t('brand.Send.not_reachable')}</Badge> {t('brand.Send.they_follow_when_they_are', { named: list(named.filter((one) => one.silent)) })}</li>}
      </ul>}
      {checked && seen && !!some.length && <p class="brand-views">{t('brand.Send.see_as_it_is_in', { seen: titleOf(seen) })} {some.map((one) => <a key={one.id} href={view(one.id)} target="_blank" rel="noopener">{one.name}</a>)}</p>}
    </div>

    <div class="settings-actions">
      <Button variant="primary" type="submit" disabled={busy || !things.length || !count || !said || !checked || !!problem}>{busy ? t('brand.Send.sending') : t('locations.ChangeForm.publish', { count })}</Button>
      {errors.rest()}
    </div>
  </form>;
}
