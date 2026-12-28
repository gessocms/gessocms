import type { ComponentChildren } from 'preact';
import { useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { Copyable } from '../connect/Copyable';
import { Button, Dialog, Input } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { Badge, Empty, Skeleton } from '../ui/kit';
import { LoadError, Problem, useLoaded } from '../ui/loaded';
import { Screen } from '../ui/Screen';
import { readable, shortDay } from '../ui/time';
import { differs, SHOWN_ONCE, useUnsaved } from '../ui/unsaved';
import { addOne, changeOne, readList, readState, removeOne, turnOff, turnOn, wayIn, type Credentials, type Installation, type List } from './api';
import { words } from './words';
import '../connect/connect.css';
import './sites.css';

const DOCS = 'https://docs.gessocms.com/run/agency/';

function Moment({ at, none }: { at: number | null | undefined; none: string }) {
  if (at === undefined) return <>{words.unknown}</>;
  if (at === null) return <>{none}</>;
  return <time dateTime={new Date(at).toISOString()} title={readable(at)}>{shortDay(at)}</time>;
}

/** How one of them is. Asked when the screen opens, and again only by the button. */
function Facts({ one }: { one: Installation }) {
  const { value, error, reload } = useLoaded((signal) => readState(one.id, signal), [one.id]);
  const problem = error || value?.problem;
  if (problem) return <Problem retry={reload}>{problem}</Problem>;
  if (!value) return <Skeleton label={words.asking(one.name)} lines={1} />;
  const other = value.version && value.own && value.version !== value.own;
  return <dl>
    <div><dt>{words.version}</dt><dd>{value.version ?? words.unknown}{other && <small>{words.otherVersion(value.own!)}</small>}</dd></div>
    <div><dt>{words.published}</dt><dd><Moment at={value.publishedAt} none={words.notPublished} />
      {value.publish === 'failed' && <Badge tone="bad">{words.failing}</Badge>}</dd></div>
    <div><dt>{words.backup}</dt><dd>{value.backupAt === null ? <Badge tone="warn">{words.noBackup}</Badge> : <Moment at={value.backupAt} none="" />}</dd></div>
    <div><dt>{words.waiting}</dt><dd>{value.waiting ?? words.unknown}</dd></div>
  </dl>;
}

function Add({ added, close }: { added: (name: string) => void; close: () => void }) {
  const empty = { name: '', url: '', key: '' };
  const [value, setValue] = useState(empty);
  const [busy, wait] = useState(false);
  const errors = useFieldErrors();
  const { mayClose } = useUnsaved(differs(value, empty));
  const change = (next: Partial<typeof value>) => { errors.clear(); setValue({ ...value, ...next }); };
  async function submit(event: Event) {
    event.preventDefault();
    if (busy) return;
    wait(true);
    errors.clear();
    try {
      await addOne(value);
      added(value.name.trim());
    } catch (cause) {
      errors.fail(cause);
      wait(false);
    }
  }
  return <form class="settings-card" onSubmit={submit}>
    <label>{words.name}
      <Input class="plain" required maxLength={64} value={value.name} disabled={busy} onInput={(e) => change({ name: e.currentTarget.value })} {...errors.at('name')} />
      {errors.note('name')}
    </label>
    <label>{words.address}
      <Input class="plain" type="url" inputMode="url" required maxLength={500} spellcheck={false} autoComplete="off" placeholder="https://cms.example.com" value={value.url} disabled={busy}
        onInput={(e) => change({ url: e.currentTarget.value })} {...errors.at('url')} />
      {errors.note('url')}
    </label>
    <label>{words.apiKey}
      <Input class="plain" type="password" maxLength={200} autoComplete="off" value={value.key} disabled={busy}
        onInput={(e) => change({ key: e.currentTarget.value })} {...errors.at('key', 'site-key-hint')} />
      {errors.note('key')}
      <small id="site-key-hint">{words.keyHint}</small>
    </label>
    <div class="settings-actions">
      <Button variant="primary" type="submit" disabled={busy || !value.name.trim() || !value.url.trim()}>{busy ? words.adding : words.add}</Button>
      <Button disabled={busy} onClick={() => { if (mayClose()) close(); }}>{words.cancel}</Button>
      {errors.rest()}
    </div>
  </form>;
}

/** The name stands above the box too. A screen reader has it from the box. */
function Shown(props: { label: string; value: string; copied?: () => void }) {
  return <div class="sites-shown"><span aria-hidden="true">{props.label}</span><Copyable {...props} /></div>;
}

function SignIn({ one, changed }: { one: Installation; changed: () => void }) {
  const [shown, show] = useState<Credentials>();
  const [taken, take] = useState(false);
  const [asked, ask] = useState(false);
  const [busy, wait] = useState(false);
  const [error, fail] = useState('');
  useUnsaved(!!shown && !taken, SHOWN_ONCE);
  async function act(work: () => Promise<unknown>) {
    wait(true);
    fail('');
    try {
      await work();
      ask(false);
    } catch (cause) {
      fail(messageOf(cause));
    } finally {
      wait(false);
    }
  }
  const on = () => void act(async () => { take(false); show(await turnOn(one.id)); });
  if (shown) return <aside class="settings-secret">
    <h3>{words.takeThere}</h3>
    <p>{words.takeThereText}</p>
    <Shown label={words.issuer} value={shown.issuer} />
    <Shown label={words.clientId} value={shown.clientId} />
    <Shown label={words.secret} value={shown.secret} copied={() => take(true)} />
    <div class="settings-actions"><Button onClick={() => { show(undefined); changed(); }}>{words.savedThere}</Button></div>
  </aside>;
  return <div class="sites-part">
    <h3>{words.signIn}</h3>
    <p>{one.signInOn ? words.signInOn : words.signInOff}</p>
    <div class="settings-actions">
      {one.signInOn ? <>
        <Button disabled={busy} onClick={() => ask(true)}>{words.newSecret}</Button>
        <Button disabled={busy} onClick={() => void act(async () => { await turnOff(one.id); changed(); })}>{words.turnOff}</Button>
      </> : <Button disabled={busy} onClick={on}>{words.turnOn}</Button>}
    </div>
    {error && !asked && <Problem>{error}</Problem>}
    {asked && <Dialog title={words.newSecret} onDismiss={() => ask(false)}>
      <p>{words.newSecretText}</p>
      {error && <Problem>{error}</Problem>}
      <div class="confirm-actions">
        <Button onClick={() => ask(false)}>{words.cancel}</Button>
        <Button variant="danger" disabled={busy} onClick={on}>{words.newSecret}</Button>
      </div>
    </Dialog>}
  </div>;
}

function Manage({ one, team, close, changed, gone }: {
  one: Installation; team: NonNullable<List['team']>; close: () => void; changed: (note?: string) => void; gone: () => void;
}) {
  const before = { name: one.name, people: one.people ?? [], key: '' };
  const [value, setValue] = useState(before);
  const [busy, wait] = useState(false);
  const [asked, ask] = useState(false);
  const [error, fail] = useState('');
  const errors = useFieldErrors();
  const dirty = differs({ ...value, people: [...value.people].sort() }, { ...before, people: [...before.people].sort() });
  const { mayClose } = useUnsaved(dirty);
  const change = (next: Partial<typeof value>) => { errors.clear(); setValue({ ...value, ...next }); };
  async function save(key: string | undefined) {
    wait(true);
    errors.clear();
    try {
      await changeOne(one.id, { name: value.name, people: value.people, key });
      setValue({ ...value, key: '' });
      changed(words.saved);
    } catch (cause) {
      errors.fail(cause);
    } finally {
      wait(false);
    }
  }
  async function remove() {
    wait(true);
    fail('');
    try {
      await removeOne(one.id);
      gone();
    } catch (cause) {
      fail(messageOf(cause));
      wait(false);
    }
  }
  const has = (id: string) => value.people.includes(id);
  return <div class="sites-manage">
    <form class="settings-card" onSubmit={(event) => { event.preventDefault(); void save(value.key.trim() || undefined); }}>
      <label>{words.name}
        <Input class="plain" required maxLength={64} value={value.name} disabled={busy} onInput={(e) => change({ name: e.currentTarget.value })} {...errors.at('name')} />
        {errors.note('name')}
      </label>
      <fieldset class="connect-levels sites-people" disabled={busy}>
        <legend>{words.people}</legend>
        {team.map(({ id, name }) => <label key={id}>
          <input type="checkbox" checked={has(id)} onChange={() => change({ people: has(id) ? value.people.filter((other) => other !== id) : [...value.people, id] })} />
          <span>{name}</span>
        </label>)}
        <small>{words.peopleHint}</small>
      </fieldset>
      <label>{one.asks ? words.newKey : words.apiKey}
        <Input class="plain" type="password" maxLength={200} autoComplete="off" value={value.key} disabled={busy}
          onInput={(e) => change({ key: e.currentTarget.value })} {...errors.at('key', 'site-new-key')} />
        {errors.note('key')}
        <small id="site-new-key">{one.asks ? words.hasKey : words.keyHint}</small>
      </label>
      <div class="settings-actions">
        <Button variant="primary" type="submit" disabled={busy || !dirty || !value.name.trim()}>{busy ? words.saving : words.save}</Button>
        {one.asks && <Button disabled={busy} onClick={() => void save('')}>{words.dropKey}</Button>}
        {errors.rest()}
      </div>
    </form>
    <SignIn one={one} changed={changed} />
    <div class="settings-actions sites-end">
      <Button variant="danger" disabled={busy} onClick={() => ask(true)}>{words.remove}</Button>
      <Button onClick={() => { if (mayClose()) close(); }}>{words.close}</Button>
    </div>
    {asked && <Dialog title={words.removeOne(one.name)} onDismiss={() => ask(false)}>
      <p>{words.removeText}</p>
      {error && <Problem>{error}</Problem>}
      <div class="confirm-actions">
        <Button onClick={() => ask(false)}>{words.cancel}</Button>
        <Button variant="danger" disabled={busy} onClick={() => void remove()}>{words.remove}</Button>
      </div>
    </Dialog>}
  </div>;
}

const host = (url: string) => url.replace(/^https?:\/\//, '');

/** The other installations that a team looks after, with how each of them is and the way in. */
export function Sites() {
  const { value, error, reload } = useLoaded(readList, []);
  const [adding, add] = useState(false);
  const [open, setOpen] = useState('');
  const [note, tell] = useState('');
  const frame = (children: ComponentChildren) => <Screen class="settings-screen connect sites"
    about={<>{words.intro} <a href={DOCS} target="_blank" rel="noopener noreferrer">{words.docs}</a></>}>{children}</Screen>;
  if (!value) return frame(error ? <LoadError retry={reload}>{words.failed}</LoadError> : <Skeleton label={words.loading} lines={4} />);
  const { installations: all, manages, team = [] } = value;
  const start = () => { tell(''); add(true); };
  const done = (said = '') => { tell(said); reload(); };
  return frame(<>
    {adding ? <Add close={() => add(false)} added={(name) => { add(false); done(words.added(name)); }} />
      : manages && all.length > 0 && <div><Button onClick={start}>{words.add}</Button></div>}
    <p role="status" class="connect-notice">{note}</p>
    {error && <LoadError retry={reload}>{words.failed}</LoadError>}
    {!all.length ? !adding && <Empty title={words.none} action={manages && <Button variant="primary" onClick={start}>{words.add}</Button>}>{manages ? words.noneText : words.noneForYou}</Empty>
      : <ul class="connect-list">
        {all.map((one) => <li key={one.id} class={open === one.id ? 'sites-open' : ''}>
          <div><strong>{one.name}</strong><small>{host(one.url)}</small></div>
          {one.asks ? <Facts one={one} /> : <p class="sites-plain">{words.noKey}</p>}
          <div class="sites-do">
            <a class="g-button g-button--secondary" href={wayIn(one)} target="_blank" rel="noopener" aria-label={`${words.openOne(one.name)}, ${words.opensNew}`}>{words.open}</a>
            {manages && <Button aria-expanded={open === one.id} aria-label={words.manageOne(one.name)} onClick={() => { tell(''); setOpen(open === one.id ? '' : one.id); }}>{words.manage}</Button>}
          </div>
          {manages && open === one.id && <Manage one={one} team={team} close={() => setOpen('')} changed={done}
            gone={() => { setOpen(''); done(words.removed(one.name)); }} />}
        </li>)}
      </ul>}
  </>);
}
