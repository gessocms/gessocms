import type { ComponentChildren } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { request } from '../api/request';
import { Button, Dialog, Input, Select } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { readable, shortDay } from '../ui/time';
import { differs, SHOWN_ONCE, useUnsaved } from '../ui/unsaved';
import { LevelChoice } from './LevelChoice';
import { command, joined, most, preselected, twins, type Connection, type Limits, type Offered, type Overview, type Reach } from './logic';
import { APPS, keys, LEVELS, limits as limitWords, NEVER_SEES, REACH, screen, TUNNELS } from './words';
import './connect.css';
import { t } from '../words';

/** A text to take somewhere else, with its button. */
function Copyable({ label, value, copied, prose }: { label: string; value: string; copied?: () => void; prose?: boolean }) {
  const [said, say] = useState('');
  async function copy() {
    try {
      await navigator.clipboard.writeText(value);
      say(screen.copied);
      copied?.();
    } catch {
      say(screen.copyByHand);
    }
  }
  return <div class={prose ? 'connect-copy connect-prose' : 'connect-copy'}>
    <Input readOnly aria-label={label} value={value} onFocus={(e) => e.currentTarget.select()} onCopy={copied} />
    <Button aria-label={`${screen.copy}: ${label}`} onClick={() => void copy()}>{screen.copy}</Button>
    <span role="status">{said}</span>
  </div>;
}

/** Asks once when the screen opens, and again only when somebody presses the button. */
function Reachable() {
  const [reach, setReach] = useState<Reach>();
  const [failed, fail] = useState(false);
  const [attempt, again] = useState(0);
  useEffect(() => {
    const controller = new AbortController();
    setReach(undefined);
    fail(false);
    request<{ reach: Reach }>('/connect/check', { method: 'POST', body: {}, signal: controller.signal }).then(
      (reply) => { if (!controller.signal.aborted) setReach(reply.reach); },
      () => { if (!controller.signal.aborted) fail(true); },
    );
    return () => controller.abort();
  }, [attempt]);
  const found = reach && REACH[reach];
  const near = reach === 'computer' || reach === 'network';
  return <div class="connect-reach">
    <div role="status">
      {found ? <>
        <p class="host-state" data-state={found.ok ? 'ok' : near ? undefined : 'failed'}>{found.title}</p>
        <p>{found.detail}</p>
      </> : <p>{failed ? screen.checkFailed : screen.checking}</p>}
    </div>
    {near && <p>{screen.tunnel} {TUNNELS.map(({ name, help }, i) => <>
      {i > 0 && ' · '}<a key={name} href={help} target="_blank" rel="noopener noreferrer">{name}</a>
    </>)}</p>}
    {(failed || (found && !near)) && <Button onClick={() => again(attempt + 1)}>{screen.check}</Button>}
  </div>;
}

function Step({ number, title, children }: { number: number; title: string; children: ComponentChildren }) {
  return <li class="connect-step">
    <span aria-hidden="true">{number}</span>
    <div><h2>{title}</h2>{children}</div>
  </li>;
}

function ends(one: Connection): string {
  if (one.kind === 'app') return one.source && one.source !== one.host ? screen.described(one.host, one.source) : screen.through(one.host);
  if (!one.endsAt) return screen.key;
  return one.endsAt > Date.now() ? screen.keyEnds(shortDay(one.endsAt)) : screen.keyEnded(shortDay(one.endsAt));
}

const owner = (one: Connection): string => one.mine ? screen.you : one.person;
/** With the time, since one person can connect an app twice on a day, and with a number for the same minute. */
const whose = (one: Connection, twin?: string): string => screen.whose(one.name, owner(one), readable(one.createdAt), twin);

function Connected({ list, ended, more }: { list: Connection[]; ended: (one: Connection) => void; more?: () => Promise<void> }) {
  const [pending, ask] = useState<Connection>();
  const [busy, wait] = useState(false);
  const [error, fail] = useState('');
  async function disconnect(one: Connection) {
    wait(true);
    fail('');
    try {
      await request('/connect/' + encodeURIComponent(one.id), { method: 'DELETE' });
      ask(undefined);
      ended(one);
    } catch (cause) {
      fail(messageOf(cause));
    } finally {
      wait(false);
    }
  }
  async function showMore() {
    wait(true);
    fail('');
    try {
      await more?.();
    } catch (cause) {
      fail(messageOf(cause));
    } finally {
      wait(false);
    }
  }
  const twin = twins(list, whose);
  return <section class="settings-section">
    <h2>{screen.connected}</h2>
    {pending && <Dialog title={screen.disconnectOne(pending.name)} onDismiss={() => { fail(''); ask(undefined); }}>
      <p>{whose(pending, twin.get(pending.id))}</p>
      <p>{screen.disconnectText(pending.name)}</p>
      {error && <p role="alert">{error}</p>}
      <div class="confirm-actions">
        <Button onClick={() => { fail(''); ask(undefined); }}>{screen.cancel}</Button>
        <Button variant="danger" disabled={busy} onClick={() => void disconnect(pending)}>{screen.disconnect}</Button>
      </div>
    </Dialog>}
    {!list.length ? <p>{screen.none}</p> : <ul class="connect-list">
      {list.map((one) => <li key={one.id}>
        <div><strong>{one.name}</strong><small>{ends(one)}</small>
          {one.stopped && !(one.endsAt && one.endsAt <= Date.now()) && <small class="connect-stopped">{screen.stopped(one.mine)}</small>}</div>
        <dl>
          <div><dt>{screen.person}</dt><dd>{owner(one)}</dd></div>
          <div><dt>{screen.since}</dt><dd><time dateTime={new Date(one.createdAt).toISOString()}>{readable(one.createdAt)}</time>{twin.has(one.id) && <> <span class="connect-twin">({twin.get(one.id)})</span></>}</dd></div>
          <div><dt>{screen.level}</dt><dd>{one.may === one.level ? LEVELS[one.level].name : screen.less(LEVELS[one.may].name)}</dd></div>
          <div><dt>{screen.used}</dt><dd>{one.lastUsedAt
            ? <time dateTime={new Date(one.lastUsedAt).toISOString()} title={readable(one.lastUsedAt)}>{shortDay(one.lastUsedAt)}</time>
            : screen.neverUsed}</dd></div>
        </dl>
        <Button aria-label={screen.disconnectOne(whose(one, twin.get(one.id)))} onClick={() => ask(one)}>{screen.disconnect}</Button>
      </li>)}
    </ul>}
    {more && <div class="connect-more">
      <p>{screen.hidden}</p>
      <Button disabled={busy} onClick={() => void showMore()}>{busy && !pending ? screen.loadingMore : screen.more}</Button>
      {error && !pending && <p role="alert">{error}</p>}
    </div>}
  </section>;
}

function KeyForm({ levels, made, close }: { levels: Offered[]; made: (key: string) => void; close: () => void }) {
  const initial = { name: '', level: preselected(levels), days: 90 as number | null };
  const [value, setValue] = useState(initial);
  const [busy, wait] = useState(false);
  const errors = useFieldErrors();
  const { mayClose } = useUnsaved(differs(value, initial));
  const change = (next: Partial<typeof value>) => {
    errors.clear();
    setValue({ ...value, ...next });
  };
  async function submit(event: Event) {
    event.preventDefault();
    wait(true);
    errors.clear();
    try {
      made((await request<{ key: string }>('/connect/keys', { method: 'POST', body: value })).key);
    } catch (cause) {
      errors.fail(cause);
      wait(false);
    }
  }
  return <form class="settings-card" onSubmit={submit}>
    <label>{keys.name}
      <Input class="plain" required maxLength={60} value={value.name} placeholder={keys.namePlaceholder} disabled={busy}
        onInput={(e) => change({ name: e.currentTarget.value })} {...errors.at('name')} />
      {errors.note('name')}
    </label>
    <LevelChoice legend={keys.level} levels={levels} value={value.level} change={(level) => change({ level })} disabled={busy} />
    <label>{keys.ends}
      <Select value={value.days ?? ''} disabled={busy} {...errors.at('days', value.days ? undefined : 'never-hint')}
        onChange={(e) => change({ days: Number(e.currentTarget.value) || null })}>
        {Object.entries(keys.days).map(([days, label]) => <option key={days} value={days}>{label}</option>)}
        <option value="">{keys.never}</option>
      </Select>
      {errors.note('days')}
      {!value.days && <small id="never-hint">{keys.neverHint}</small>}
    </label>
    <div class="settings-actions">
      <Button variant="primary" type="submit" disabled={busy || !value.name.trim()}>{busy ? keys.creating : keys.create}</Button>
      <Button disabled={busy} onClick={() => { if (mayClose()) close(); }}>{screen.cancel}</Button>
      {errors.rest()}
    </div>
  </form>;
}

function Keys({ levels, off, changed }: { levels: Offered[]; off: boolean; changed: () => void }) {
  const [open, setOpen] = useState(false);
  const [key, setKey] = useState('');
  const [taken, take] = useState(false);
  useUnsaved(!!key && !taken, SHOWN_ONCE);
  return <section class="settings-section">
    <h2>{keys.title}</h2>
    <p>{keys.intro}</p>
    {key ? <aside class="settings-secret">
      <h2>{keys.shown}</h2>
      <p>{keys.once}</p>
      <Copyable label={keys.label} value={t('connect.Connect.authorization_bearer', { key })} copied={() => take(true)} />
      <div class="settings-actions"><Button onClick={() => { setKey(''); take(false); }}>{keys.saved}</Button></div>
    </aside>
      : open ? <KeyForm levels={levels} close={() => setOpen(false)} made={(next) => { setKey(next); setOpen(false); changed(); }} />
      : <div><Button disabled={off} onClick={() => setOpen(true)}>{keys.make}</Button></div>}
  </section>;
}

const FIELDS = ['perMinute', 'perDay', 'kilobytes'] as const;

function LimitForm({ saved }: { saved: Limits }) {
  const pick = (from: Limits) => Object.fromEntries(FIELDS.map((name) => [name, String(from[name])])) as Record<keyof Limits, string>;
  const [last, setLast] = useState(() => pick(saved));
  const [value, setValue] = useState(last);
  const [busy, wait] = useState(false);
  const [note, tell] = useState('');
  const errors = useFieldErrors();
  const dirty = differs(value, last);
  useUnsaved(dirty);
  async function submit(event: Event) {
    event.preventDefault();
    wait(true);
    errors.clear();
    try {
      const body = Object.fromEntries(FIELDS.map((name) => [name, Number(value[name])]));
      const next = pick(await request<Limits>('/connect/limits', { method: 'PUT', body }));
      setLast(next);
      setValue(next);
      tell(limitWords.saved);
    } catch (cause) {
      errors.fail(cause);
    } finally {
      wait(false);
    }
  }
  return <form class="settings-section" onSubmit={submit}>
    <h2>{limitWords.title}</h2>
    <p>{limitWords.intro}</p>
    <div class="settings-fields">
      {FIELDS.map((name) => <label key={name}>{limitWords[name]}
        <Input type="number" min={1} step={1} required value={value[name]} disabled={busy}
          onInput={(e) => { errors.clear(); tell(''); setValue({ ...value, [name]: e.currentTarget.value }); }} {...errors.at(name)} />
        {errors.note(name)}
      </label>)}
    </div>
    <div class="settings-actions">
      <Button type="submit" disabled={busy || !dirty}>{busy ? limitWords.saving : limitWords.save}</Button>
      {errors.rest()}
      {note && <span role="status">{note}</span>}
    </div>
  </form>;
}

export function Connect() {
  const [data, setData] = useState<Overview>();
  const [error, fail] = useState('');
  const [notice, tell] = useState('');
  async function load() {
    fail('');
    try {
      setData(await request<Overview>('/connect'));
    } catch (cause) {
      fail(messageOf(cause));
    }
  }
  useEffect(() => { void load(); }, []);
  const heading = <h1 class="screen-title">{screen.title}</h1>;
  if (!data) return <section class="settings-panel connect">
    {heading}
    {error ? <p role="alert">{screen.failed} {error} <Button onClick={() => void load()}>{screen.retry}</Button></p>
      : <p role="status">{screen.loading}</p>}
  </section>;
  const chosen = preselected(data.levels);
  return <section class="settings-panel connect">
    <header>{heading}<p>{screen.intro(most(data.levels))}</p>{data.demo && <p><strong>{data.demo}</strong></p>}</header>
    <div class="connect-columns">
      <ol class="connect-steps">
        <Step number={1} title={screen.address}>
          <Copyable label={screen.addressLabel} value={data.address} />
          {!data.demo && <Reachable />}
        </Step>
        <Step number={2} title={screen.paste}>
          <ul class="connect-apps">
            {APPS.map((app) => <li key={app.name}>
              <h3>{app.name}</h3>
              <p>{app.steps}</p>
              {app.name === 'Claude Code' && <Copyable label={screen.command} value={command(data.address)} />}
              <a href={app.help} target="_blank" rel="noopener noreferrer">{screen.help(app.name)}</a>
            </li>)}
          </ul>
        </Step>
        <Step number={3} title={screen.sentence}>
          <Copyable prose label={screen.sentence} value={screen.example} />
        </Step>
      </ol>
      <aside class="settings-card">
        <h2>{screen.may}</h2>
        <p>{screen.mayIntro}</p>
        <ul class="connect-may">
          {data.levels.map(({ level, allowed, tools }) => <li key={level}>
            <strong>{LEVELS[level].name}</strong>{data.levels.length > 1 && level === chosen && <span>{screen.suggested}</span>}
            <p>{LEVELS[level].detail}</p>
            <small>{allowed ? screen.tools(tools) : screen.notYours}</small>
          </li>)}
        </ul>
        <p>{NEVER_SEES}</p>
      </aside>
    </div>
    <p role="status" class="connect-notice">{notice}</p>
    {error && <p role="alert">{error}</p>}
    <Connected list={data.connections} ended={(one) => {
      setData({ ...data, connections: data.connections.filter(({ id }) => id !== one.id) });
      tell(screen.disconnected(one.name));
    }} more={data.next ? async () => {
      const part = await request<Pick<Overview, 'connections' | 'next'>>('/connect/others?after=' + encodeURIComponent(data.next!));
      setData((now) => now && { ...now, connections: joined(now.connections, part.connections), next: part.next });
    } : undefined} />
    <Keys levels={data.levels} off={!!data.demo} changed={() => void load()} />
    {data.limits && <LimitForm saved={data.limits} />}
  </section>;
}
