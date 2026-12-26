import { useEffect, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { Button, Input } from '../ui/controls';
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

const STATES: Record<string, string> = { new: t('locations.Send.new'), changed: t('locations.Send.changed'), same: t('locations.Send.as_it_was_sent'), gone: t('locations.Send.goes_away') };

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
  return <Screen class="settings-screen brand" title={t('locations.Send.send_a_change')} back={{ label: t('locations.Send.locations'), onClick: back }}>
    {loaded.error && !value ? <LoadError retry={loaded.reload}>{loaded.error}</LoadError>
      : !value ? <Skeleton rows label={t('locations.Send.looking_for_what_changed')} />
      : !value.shared.length ? <Empty title={t('locations.Send.nothing_is_shared_yet')}>{t('locations.Send.choose_under_shared_what_locations')}</Empty>
      : <Form api={api} {...value} sent={sent} />}
  </Screen>;
}

function Form({ api, shared, locations, groups, sent }: { api: Brand; shared: Shared[]; locations: Location[]; groups: Group[]; sent: () => void }) {
  const changed = shared.filter(({ state }) => state !== 'same');
  const [things, setThings] = useState(changed.map(({ id }) => id));
  const [more, setMore] = useState(!changed.length);
  const [reach, setReach] = useState<Audience>(EVERYWHERE);
  const [replaces, setReplaces] = useState(false);
  const [title, setTitle] = useState('');
  const [when, setWhen] = useState({ starts: '', ends: '' });
  const [checked, setChecked] = useState<Checked>();
  const [problem, setProblem] = useState('');
  const [busy, setBusy] = useState(false);
  const errors = useFieldErrors();
  const body = { title, things, reach, starts: when.starts || null, ends: when.ends || null, replaces: replaces ? things : [] };
  const asks = JSON.stringify([things, reach]);
  useEffect(() => {
    if (!things.length) return setChecked(undefined);
    let live = true;
    const wait = setTimeout(() => {
      api.post<Checked>('/changes/check', { things, reach }).then(
        (found) => { if (live) { setChecked(found); setProblem(''); } },
        (cause) => { if (live) setProblem(messageOf(cause)); },
      );
    }, 200);
    return () => { live = false; clearTimeout(wait); };
  }, [asks]);

  const present = locations.filter(({ state }) => state !== 'left');
  const count = reached(reach, present, groups).length;
  const shown = more ? shared : changed;
  const named = checked?.locations ?? [];
  const missing = named.filter((one) => one.missing.length);
  const own = named.filter((one) => one.own.length);
  const places = named.filter((one) => one.places.length);
  const along = checked?.things.filter((one) => one.along) ?? [];
  const list = (all: { name: string }[]) => (all.length > 6 ? t('locations.names.and_more', { names: all.slice(0, 5).map(({ name }) => name).join(', '), count: all.length - 5 }) : all.map(({ name }) => name).join(', '));
  // Three that differ: the first, the last and one in the middle.
  const some = named.length > 3 ? [named[0], named[named.length >> 1], named[named.length - 1]] : named;
  const seen = checked?.things.find((one) => one.kind === 'page' && one.state !== 'gone') ?? checked?.things.find((one) => one.kind === 'entry' && one.state !== 'gone');
  const view = (location: string) => `/api/editor${api.base}/preview/${location}/${seen!.kind}/${seen!.id}`;

  return <form class="brand-send" onSubmit={async (event) => {
    event.preventDefault();
    setBusy(true);
    try {
      await api.post('/changes', body);
      sent();
    } catch (cause) {
      errors.fail(cause);
      setBusy(false);
    }
  }}>
    <div class="settings-card"><fieldset class="brand-what"><legend>{t('locations.Send.what')}</legend>
      {!changed.length && <p>{t('locations.Send.nothing_changed_since_the_last')}</p>}
      {shown.map((one) => <label class="check" key={one.id}>
        <input type="checkbox" checked={things.includes(one.id)} disabled={busy} onChange={(e) => setThings(e.currentTarget.checked ? [...things, one.id] : things.filter((id) => id !== one.id))} />
        <span>{titleOf(one)} <small>{kindOf(one.kind)}{one.lang && ` · ${languageName(one.lang)}`} · {STATES[one.state]}</small></span>
      </label>)}
      {!more && shared.length > changed.length && <Button variant="ghost" onClick={() => setMore(true)}>{t('locations.Send.show_what_did_not_change')}</Button>}
      {errors.note('things')}
      {!!along.length && <p class="settings-note">{t('locations.Send.goes_along_because_it_is', { along: along.map(titleOf).join(', ') })}</p>}
    </fieldset></div>

    <div class="settings-card">
      <Reach value={reach} change={setReach} locations={present} groups={groups} disabled={busy} />
      <details>
        <summary>{t('locations.Send.name_and_time')}</summary>
        <div class="settings-fields">
          <label>{t('locations.Send.name_of_the_change')}<Input maxLength={200} value={title} disabled={busy} onInput={(e) => setTitle(e.currentTarget.value)} {...errors.at('title')} />{errors.note('title')}</label>
          <label>{t('locations.Send.starts')}<Input type="datetime-local" value={when.starts} disabled={busy} onInput={(e) => setWhen({ ...when, starts: e.currentTarget.value })} {...errors.at('starts')} />{errors.note('starts')}</label>
          <label>{t('locations.Send.ends')}<Input type="datetime-local" value={when.ends} disabled={busy} onInput={(e) => setWhen({ ...when, ends: e.currentTarget.value })} {...errors.at('ends')} />{errors.note('ends')}</label>
        </div>
        <small>{t('locations.Send.by_the_clock_of_each')}</small>
      </details>
    </div>

    <div class="settings-card" aria-live="polite">
      <h2>{t('locations.Send.before_it_goes_out')}</h2>
      {problem && <Problem>{problem}</Problem>}
      {!checked && !problem && <p>{things.length ? t('locations.Send.looking_at_each_location') : t('locations.Send.choose_something_to_send')}</p>}
      {checked && <ul class="brand-notes">
        <li><Badge tone="plain">{t('locations.Send.at', { count })}</Badge></li>
        {!!missing.length && <li><Badge tone="bad">{t('locations.Send.value_missing')}</Badge> {t('locations.Send.is_empty_there_what_needs', { missing: list(missing), value: inBraces([...new Set(missing.flatMap((one) => one.missing))]) })}</li>}
        {!!checked.unknown.length && <li><Badge tone="warn">{t('locations.Send.not_a_value')}</Badge> {t('locations.Send.is_shown_as_it_is', { unknown: inBraces(checked.unknown) })}</li>}
        {!!places.length && <li><Badge tone="warn">{t('locations.Send.a_place_goes_away')}</Badge> {t('locations.Send.what_stands_there_is_kept', { places: list(places), flatMap: places.flatMap((one) => one.places).slice(0, 5).join(', ') })}</li>}
        {!!own.length && <li><Badge tone="warn">{t('locations.Send.own_version')}</Badge> {t('locations.Send.own', { count: own.length })} {list(own)}
          <div class="brand-choice">
            <label class="check"><input type="radio" name="own" checked={!replaces} disabled={busy} onChange={() => setReplaces(false)} /> {t('locations.Send.keep_theirs')}</label>
            <label class="check"><input type="radio" name="own" checked={replaces} disabled={busy} onChange={() => setReplaces(true)} /> {t('locations.Send.replace_them')}</label>
          </div>
        </li>}
        {named.some((one) => one.silent) && <li><Badge>{t('locations.Send.not_reachable')}</Badge> {t('locations.Send.they_follow_when_they_are', { named: list(named.filter((one) => one.silent)) })}</li>}
      </ul>}
      {checked && seen && !!some.length && <p class="brand-views">{t('locations.Send.see_as_it_is_in', { seen: titleOf(seen) })} {some.map((one) => <a key={one.id} href={view(one.id)} target="_blank" rel="noopener">{one.name}</a>)}</p>}
    </div>

    <div class="settings-actions">
      <Button variant="primary" type="submit" disabled={busy || !things.length || !count || !checked}>{busy ? t('locations.Send.sending') : t('locations.Send.publish', { count })}</Button>
      {errors.rest()}
    </div>
  </form>;
}
