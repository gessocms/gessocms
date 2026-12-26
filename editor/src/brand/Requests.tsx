import { useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { Button, Input } from '../ui/controls';
import { Badge, Empty, Skeleton, type Tone } from '../ui/kit';
import { LoadError, Problem, useLoaded } from '../ui/loaded';
import { plainDay, readable } from '../ui/time';
import { t } from '../words';
import type { Asked, Brand } from './api';

export const STATES: Record<Asked['state'], [name: string, tone: Tone]> = {
  open: [t('brand.Requests.waits_for_an_answer'), 'plan'], due: [t('brand.Requests.agreed_on_its_day'), 'plan'], yes: [t('brand.Requests.agreed'), 'good'], no: [t('brand.Requests.declined'), 'bad'], over: [t('brand.Requests.over'), 'plain'],
};

/** What a request asks for, in one line. */
export const askedFor = ({ kind, title }: Pick<Asked, 'kind' | 'title'>) =>
  kind === 'on' ? t('brand.Requests.switch_on', { title }) : kind === 'off' ? t('brand.Requests.switch_off', { title }) : t('brand.Requests.put_online', { title });

interface Added { location: string; name: string | null; thing: string; title: string; says: string }

/** What locations ask for: to offer a service or not, or to put online what they wrote. Beside the latter is what they added themselves. */
export function Requests({ api, about, changed }: { api: Brand; about: 'services' | 'added'; changed: () => void }) {
  const { value, error, reload } = useLoaded(async (signal) => {
    const [{ requests }, { additions }] = await Promise.all([
      api.get<{ requests: Asked[] }>('/requests', signal),
      about === 'added' ? api.get<{ additions: Added[] }>('/additions', signal) : { additions: [] },
    ]);
    return { requests: requests.filter(({ kind }) => (kind === 'content') === (about === 'added')), additions };
  }, [api.base, about]);
  const [chosen, setChosen] = useState<string[]>([]);
  const [answer, setAnswer] = useState('');
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState('');
  const [notice, setNotice] = useState('');
  if (error && !value) return <LoadError retry={reload}>{error}</LoadError>;
  if (!value) return <Skeleton rows label={t('brand.Requests.loading_requests')} />;
  if (about === 'services' && !value.requests.length) return null;
  const run = async (work: () => Promise<string>) => {
    setBusy(true);
    setProblem('');
    try {
      setNotice(await work());
      reload();
      changed();
    } catch (cause) {
      setProblem(messageOf(cause));
    } finally {
      setBusy(false);
    }
  };
  const decide = (ids: string[], yes: boolean) => run(async () => {
    await api.post('/requests', { ids, yes, answer });
    setChosen([]);
    setAnswer('');
    return yes ? t('brand.Requests.agreed_2') : t('brand.Requests.declined_2');
  });
  const open = value.requests.filter(({ state }) => state === 'open');
  const done = value.requests.filter(({ state }) => state !== 'open');
  const all = chosen.length === open.length && !!open.length;
  return <div class="brand-part">
    {problem && <Problem>{problem}</Problem>}
    <p role="status" class={notice ? '' : 'sr-only'}>{notice}</p>
    {about === 'added' && !open.length && !value.additions.length && <Empty title={t('locations.Added.none')}>{t('brand.Requests.when_a_location_asks_to')}</Empty>}
    {!!open.length && <>
      <h2 class="loc-title">{t('locations.Services.asked', { count: open.length })}</h2>
      <div class="brand-tools brand-decide">
        <label class="check"><input type="checkbox" checked={all} onChange={() => setChosen(all ? [] : open.map(({ id }) => id))} /> {t('brand.Requests.all')}</label>
        <Input aria-label={t('brand.Requests.answer_to_the_location')} placeholder={t('brand.Requests.answer_optional')} maxLength={1000} value={answer} onInput={(e) => setAnswer(e.currentTarget.value)} />
        <Button variant="primary" disabled={busy || !chosen.length} onClick={() => void decide(chosen, true)}>{t('brand.Requests.agree', { count: chosen.length })}</Button>
        <Button disabled={busy || !chosen.length} onClick={() => void decide(chosen, false)}>{t('brand.Requests.decline', { count: chosen.length })}</Button>
      </div>
      <ul class="settings-list">{open.map((one) => <li class="settings-card" key={one.id}>
        <label class="check">
          <input type="checkbox" checked={chosen.includes(one.id)} onChange={(e) => setChosen(e.currentTarget.checked ? [...chosen, one.id] : chosen.filter((id) => id !== one.id))} />
          <span><strong>{one.location}: {askedFor(one)}</strong>
            <small>{readable(one.createdAt)}{one.day && t('brand.Requests.from', { day: plainDay(one.day) })}</small>
            {one.reason && <span class="brand-says">{one.reason}</span>}
            {one.says && <span class="brand-says brand-text">{one.says}</span>}
          </span>
        </label>
      </li>)}</ul>
    </>}
    {!!value.additions.length && <section class="settings-section">
      <h2>{t('locations.Added.sections')}</h2>
      <ul class="settings-list">{value.additions.map((one) => <li class="settings-card" key={one.location + one.thing}>
        <div class="settings-row">
          <div><h3>{one.name}: {one.title}</h3><p class="brand-text">{one.says}</p></div>
          <Button disabled={busy} onClick={() => void run(async () => {
            const { lostFiles } = await api.post<{ lostFiles: number }>('/additions', { location: one.location, thing: one.thing });
            return t('brand.Requests.there_is_a_shared_part') + (lostFiles ? t('brand.Requests.its_pictures_are_not_here') : '');
          })}>{t('locations.Added.use')}</Button>
        </div>
      </li>)}</ul>
    </section>}
    {!!done.length && <details>
      <summary>{t('brand.Requests.answered_before')}</summary>
      <ul class="brand-open">{done.slice(0, 100).map((one) => <li key={one.id}><strong>{one.location}: {askedFor(one)}</strong> <Badge tone={STATES[one.state][1]}>{STATES[one.state][0]}</Badge> {one.answer}</li>)}</ul>
    </details>}
  </div>;
}
