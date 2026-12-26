import { useEffect, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { Button, Dialog, Input, Table } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { Badge } from '../ui/kit';
import { Problem } from '../ui/loaded';
import { plainDay, readable } from '../ui/time';
import { Screen } from '../ui/Screen';
import { differs, useUnsaved } from '../ui/unsaved';
import { t } from '../words';
import { again, type Brand, type HomeState, type Service, type Thing } from './api';
import { kindOf, titleOf } from './names';
import { askedFor, STATES } from './Requests';

const WHAT = { new: t('locations.Home.new'), changed: t('locations.Home.changed'), gone: t('locations.Home.goes_away') };
const MAY: Record<Thing['sharing'], string> = { fixed: t('locations.Home.fixed'), free: t('locations.Home.free_to_change'), own: t('locations.Home.filled_in_here') };

const linkTo = ({ kind, id }: Thing) => (kind === 'page' || kind === 'part' || kind === 'layout' ? `/editor/?page=${encodeURIComponent(id)}` : kind === 'entry' ? `?tab=Collections&item=${encodeURIComponent(id)}` : kind === 'type' ? `?tab=Collections&collection=${encodeURIComponent(id)}` : undefined);

/** What a location has from head office, what it can change, and what it asks for. */
export function Home({ api, home, manages, reload }: { api: Brand; home: HomeState; manages: boolean; reload: () => void }) {
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState('');
  const [notice, setNotice] = useState('');
  const [leaving, setLeaving] = useState(false);
  const [asking, setAsking] = useState<{ kind: 'on' | 'off' | 'content'; thing: string; title: string }>();
  const run = async (work: () => Promise<unknown>, said = '') => {
    setBusy(true);
    setProblem('');
    setNotice('');
    try {
      await work();
      setNotice(said);
    } catch (cause) {
      setProblem(messageOf(cause));
    } finally {
      setBusy(false);
      reload();
    }
  };
  // Somebody is here now, so ask head office once whether there is something new.
  useEffect(() => {
    if (home.connected) void api.post('/home/check', { take: false }).then(reload, reload);
  }, [api.base]);

  const troubles = home.things.filter((one) => one.trouble);
  const places = home.things.filter((one) => one.place);
  const own = home.things.filter((one) => one.own);
  const others = home.things.filter((one) => !one.place && one.kind !== 'entry');
  const pending = (service: Service) => home.requests?.find((one) => one.thing === service.id && (one.state === 'open' || one.state === 'due'));
  const ask = (kind: 'on' | 'off' | 'content', thing: string, title: string) =>
    (home.trusted && kind !== 'content' ? void run(() => api.post('/home/requests', { kind, thing })) : setAsking({ kind, thing, title }));

  return <Screen class="settings-screen brand" about={t('locations.Home.this_website_is_a_location', { name: home.name })}>
    {asking && <Ask asking={asking} close={() => setAsking(undefined)} send={(body) => { setAsking(undefined); void run(() => api.post('/home/requests', body), t('locations.Home.head_office_has_your_request')); }} />}
    {leaving && <Dialog title={t('locations.Home.leave', { name: home.name })} onDismiss={() => setLeaving(false)}>
      <p>{t('locations.Home.every_page_stays_online_as')}</p>
      <div class="confirm-actions">
        <Button onClick={() => setLeaving(false)}>{t('locations.Home.cancel')}</Button>
        <Button variant="danger" onClick={() => { setLeaving(false); void run(async () => {
        await api.drop('/home');
        again();
      }); }}>{t('locations.Home.leave_2')}</Button>
      </div>
    </Dialog>}
    {problem && <Problem>{problem}</Problem>}
    <p role="status" class={notice ? '' : 'sr-only'}>{notice}</p>

    <section class="settings-card">
      <div class="settings-row">
        <div>
          <h2>{home.update ? t('locations.Home.something_new_from_head_office') : home.first ? t('locations.Home.waiting_for_the_first_pages') : t('locations.Home.up_to_date')}</h2>
          <p>{home.contactAt ? t('locations.Home.last_contact', { contactAt: readable(home.contactAt) }) : t('locations.Home.no_contact_yet')} {home.trouble && <span class="field-error">{home.trouble}</span>}</p>
        </div>
        <div class="settings-actions">
          {home.back && <Button disabled={busy} onClick={() => void run(() => api.post('/home/back'), t('locations.Home.the_version_before_is_back'))}>{t('locations.Home.back_to_the_version_before')}</Button>}
          <Button variant={home.update ? 'primary' : 'secondary'} disabled={busy || !home.connected} onClick={() => void run(() => api.post('/home/check', { take: true }))}>{busy ? t('locations.Home.working') : home.update ? t('locations.Home.take_it_over') : t('locations.Home.look_for_something_new')}</Button>
        </div>
      </div>
      {home.update && <ul class="brand-open">{home.update.map((one, at) => <li key={at}><strong>{titleOf(one)}</strong> {kindOf(one.kind)} · {WHAT[one.what]}</li>)}</ul>}
      {!home.connected && <p>{t('locations.Home.the_connection_has_ended_ask')}</p>}
      {(!home.connected || !!home.trouble) && manages && <Again api={api} done={reload} />}
    </section>

    {!!troubles.length && <section class="settings-card">
      <h2>{t('locations.Home.needs_a_look')}</h2>
      <ul class="brand-open">{troubles.map((one) => <li key={one.id}><strong>{titleOf(one)}</strong> {one.trouble}
        {one.kind === 'page' && <Button disabled={busy} onClick={() => void run(() => api.post(`/home/things/${one.id}`, { to: 'room' }))}>{t('locations.Home.move_the_page_in_the')}</Button>}
      </li>)}</ul>
    </section>}

    {!!places.length && <section class="settings-card">
      <h2>{t('locations.Home.your_own_sections')}</h2>
      <p>{t('locations.Home.head_office_keeps_a_place')}</p>
      <ul class="settings-list">{places.map((one) => {
        const { asks, filled, agreed, request } = one.place!;
        const waits = request?.state === 'open';
        return <li class="settings-row" key={one.id}>
          <div><h3>{titleOf(one)}</h3><p>{!filled ? t('locations.Home.nothing_there_yet') : asks && !agreed ? t('locations.Home.not_all_of_it_is') : t('locations.Home.online')}{request && ` · ${STATES[request.state][0]}`}{request?.answer && `: ${request.answer}`}</p></div>
          <div class="settings-actions">
            {asks && <Button disabled={busy || waits} onClick={() => ask('content', one.id, titleOf(one))}>{t('locations.Home.ask_to_put_it_online')}</Button>}
            <a class="g-button g-button--secondary" href={linkTo(one)}>{t('locations.Home.edit')}</a>
          </div>
        </li>;
      })}</ul>
    </section>}

    {!!home.services.length && <section class="settings-card">
      <h2>{t('locations.Home.what_you_offer')}</h2>
      {!home.trusted && <p>{t('locations.Home.head_office_decides_about_these')}</p>}
      <Table caption={t('locations.Home.what_you_offer')}>
        <thead><tr><th scope="col">{t('locations.Home.name')}</th><th scope="col">{t('locations.Home.here')}</th><th scope="col"><span class="sr-only">{t('locations.Home.actions')}</span></th></tr></thead>
        <tbody>{home.services.map((one) => {
          const asked = pending(one);
          return <tr key={one.id}>
            <th scope="row">{one.title}<small>{one.type}</small></th>
            <td><Badge tone={one.on ? 'good' : 'plain'}>{one.on ? t('locations.Home.on') : t('locations.Home.off')}</Badge></td>
            <td>{asked ? <small>{STATES[asked.state][0]}{asked.day && ` (${plainDay(asked.day)})`}</small>
              : <Button disabled={busy} aria-label={`${one.on ? t('locations.Home.switch_off') : t('locations.Home.switch_on')}: ${one.title}`} onClick={() => ask(one.on ? 'off' : 'on', one.id, one.title)}>{one.on ? t('locations.Home.switch_off') : t('locations.Home.switch_on')}</Button>}</td>
          </tr>;
        })}</tbody>
      </Table>
    </section>}

    {!!home.values && !!Object.keys(home.values).length && <ValuesForm api={api} values={home.values} saved={reload} />}

    {!!own.length && <section class="settings-card">
      <h2>{t('locations.Home.your_own_versions')}</h2>
      <p>{t('locations.Home.you_changed_these_they_stay')}</p>
      <ul class="settings-list">{own.map((one) => <li class="settings-row" key={one.id}><h3>{titleOf(one)}</h3>
        <Button disabled={busy} onClick={() => void run(() => api.post(`/home/things/${one.id}`, { to: 'theirs' }), t('locations.Home.the_version_of_head_office'))}>{t('locations.Home.use_the_one_of_head')}</Button></li>)}</ul>
    </section>}

    {!!others.length && <details class="settings-card">
      <summary>{t('locations.Home.from_head_office', { count: others.length })}</summary>
      <ul class="brand-open">{others.map((one) => {
        const href = linkTo(one);
        return <li key={one.id}>{href ? <a href={href}>{titleOf(one)}</a> : <strong>{titleOf(one)}</strong>} {kindOf(one.kind)} · {MAY[one.sharing]}{one.adds && t('locations.Home.you_can_add_entries')}</li>;
      })}</ul>
    </details>}

    {!!home.requests?.length && <details class="settings-card">
      <summary>{t('locations.Home.your_requests')}</summary>
      <ul class="brand-open">{home.requests.map((one) => <li key={one.id}><strong>{askedFor(one)}</strong> <Badge tone={STATES[one.state][1]}>{STATES[one.state][0]}</Badge> {one.answer}<small> {readable(one.createdAt)}</small></li>)}</ul>
    </details>}

    {manages && <div class="settings-actions"><Button disabled={busy} onClick={() => setLeaving(true)}>{t('locations.Home.leave_this_brand')}</Button></div>}
  </Screen>;
}

function Ask({ asking, close, send }: { asking: { kind: 'on' | 'off' | 'content'; thing: string; title: string }; close: () => void; send: (body: object) => void }) {
  const [reason, setReason] = useState('');
  const [day, setDay] = useState('');
  return <Dialog title={askedFor(asking)} class="brand-form" onDismiss={close}>
    <form onSubmit={(event) => {
      event.preventDefault();
      send({ kind: asking.kind, thing: asking.thing, reason: reason.trim(), day: day || null });
    }}>
      <label>{t('locations.Home.reason')}<textarea class="g-input" rows={3} maxLength={1000} value={reason} onInput={(e) => setReason(e.currentTarget.value)} /></label>
      {asking.kind !== 'content' && <label>{t('locations.Home.from_which_day_optional')}<Input type="date" value={day} onInput={(e) => setDay(e.currentTarget.value)} /></label>}
      <div class="confirm-actions"><Button onClick={close}>{t('locations.Home.cancel')}</Button><Button variant="primary" type="submit">{t('locations.Home.ask_head_office')}</Button></div>
    </form>
  </Dialog>;
}

function ValuesForm({ api, values, saved }: { api: Brand; values: Record<string, string>; saved: () => void }) {
  const [draft, setDraft] = useState(values);
  const [busy, setBusy] = useState(false);
  const errors = useFieldErrors();
  const dirty = differs(draft, values);
  useUnsaved(dirty);
  return <form class="settings-card" onSubmit={async (event) => {
    event.preventDefault();
    setBusy(true);
    errors.clear();
    try {
      await api.put('/home/values', { values: draft });
      saved();
    } catch (cause) {
      errors.fail(cause);
    } finally {
      setBusy(false);
    }
  }}>
    <h2>{t('locations.Home.facts_about_your_location')}</h2>
    <p>{t('locations.Home.head_office_uses_them_in')}</p>
    <div class="settings-fields">{Object.keys(values).filter((key) => key !== 'name').map((key) => <label key={key}>{`{${key}}`}
      <Input maxLength={2000} value={draft[key] ?? ''} disabled={busy} onInput={(e) => { errors.clear(); setDraft({ ...draft, [key]: e.currentTarget.value }); }} {...errors.at('values')} />
    </label>)}</div>
    {errors.note('values')}
    <div class="settings-actions"><Button variant="primary" type="submit" disabled={busy || !dirty}>{t('locations.Home.save')}</Button>{errors.rest()}</div>
  </form>;
}

/** A new invitation for a website whose connection ended, or whose head office moved. */
function Again({ api, done }: { api: Brand; done: () => void }) {
  const [invitation, setInvitation] = useState('');
  const [busy, setBusy] = useState(false);
  const errors = useFieldErrors();
  return <form onSubmit={async (event) => {
    event.preventDefault();
    setBusy(true);
    try {
      await api.post('/home', { invitation: invitation.trim() });
      setInvitation('');
      done();
    } catch (cause) {
      errors.fail(cause);
    } finally {
      setBusy(false);
    }
  }}>
    <label>{t('locations.Home.new_invitation')}
      <textarea class="g-input" required rows={3} spellcheck={false} value={invitation} disabled={busy} onInput={(e) => { errors.clear(); setInvitation(e.currentTarget.value); }} {...errors.at('invitation')} />
      {errors.note('invitation')}
    </label>
    <div class="settings-actions"><Button type="submit" disabled={busy || !invitation.trim()}>{t('locations.Home.connect_again')}</Button>{errors.rest()}</div>
  </form>;
}
