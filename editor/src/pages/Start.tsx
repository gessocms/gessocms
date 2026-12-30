/** "Put your site online": one's own facts for the made-up ones of a starter, then the pages that go out together. */
import { useEffect, useRef, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { request, RequestError } from '../api/request';
import { can } from '../state/role';
import { Button, Input } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { Skeleton } from '../ui/kit';
import { LoadError, Problem, useLoaded } from '../ui/loaded';
import { announce } from '../ui/notice';
import { useUnsaved } from '../ui/unsaved';
import { withApproval } from './approvals';
import { isOwn, factName, fields, firstPut, goLabel, home, keyOf, leftName, leftOn, listed, placesOf, placeUrl, stateOf, type Left, type Sample, type StartPage, type StartState } from './startLogic';
import { Thumbnail } from './Thumbnail';
import { ToInternet } from './toInternet';
import './start.css';
import { t } from '../words';
import { LANGUAGE } from '../words/speak';

export function Start({ siteId, desk, url, onlyHere, changed }: {
  siteId: string;
  /** What stands around every screen, a new one each time it is read. */
  desk?: object;
  /** Where visitors find the site, once it is online. */
  url: string | null;
  /** Nobody but this computer can open it. */
  onlyHere?: boolean;
  changed: () => void;
}) {
  const base = `/sites/${encodeURIComponent(siteId)}/start`;
  const { value, set, error, reload } = useLoaded((signal) => request<StartState>(base, { signal }), [siteId]);
  if (url) {
    return (
      <section class="start start--done" aria-labelledby="start-done">
        <h2 id="start-done">{onlyHere ? t('pages.start.here') : t('pages.start.done')}</h2>
        <p>{onlyHere ? t('pages.start.here_hint') : t('pages.start.done_hint')} <a href={url} target="_blank" rel="noopener noreferrer">{t('pages.frame.view_site')}</a></p>
        {onlyHere && <p><ToInternet /></p>}
      </section>
    );
  }
  if (error) return <LoadError retry={reload}>{t('pages.start.failed')}</LoadError>;
  if (!value) return <Skeleton label={t('pages.start.loading')} lines={5} />;
  if (value.online || !value.pages.length) return null;
  return <Steps siteId={siteId} desk={desk} base={base} start={value} set={set} changed={changed} />;
}

type Saving = 'saving' | 'saved';

function Steps({ siteId, desk, base, start, set, changed }: { siteId: string; desk?: object; base: string; start: StartState; set: (next: StartState) => void; changed: () => void }) {
  /** What is typed and not stored yet, by field. */
  const [typing, show] = useState<Record<string, string>>({});
  const typed = useRef(typing);
  const write = (next: Record<string, string>) => show((typed.current = next));
  const [state, mark] = useState<Record<string, Saving>>({});
  // Leaving a field stores it, and closing the tab does not leave it first.
  useUnsaved(Object.keys(typing).some((key) => state[key] !== 'saving'));
  const [picked, pick] = useState<Record<string, boolean>>({});
  const [busy, wait] = useState(false);
  /** The same at once: a second press can come before the button is drawn again. */
  const working = useRef(false);
  const [blocked, block] = useState<{ id: string; message: string }>();
  const errors = useFieldErrors();
  const [refused, refuse] = useState('');
  const [sent, tell] = useState(false);
  /** One after the other: each answer is the whole state. */
  const queue = useRef(Promise.resolve());
  const form = useRef<HTMLFormElement>(null);
  const list = useRef<HTMLUListElement>(null);

  // A page can go online in another tab, or by somebody else. Nothing changes under whoever types.
  const read = useRef(desk);
  useEffect(() => {
    const idle = () => !working.current && !Object.keys(typed.current).length;
    if (read.current === desk || !idle()) return;
    read.current = desk;
    queue.current = queue.current.then(() => request<StartState>(base)).then((next) => { if (idle()) set(next); }, () => {});
  }, [desk]);

  const all = fields(start);
  const valueOf = (fact: (typeof all)[number]) => typing[keyOf(fact)] ?? fact.now;
  const isGiven = (fact: (typeof all)[number]) => isOwn(fact, valueOf(fact).trim());
  const missing = all.filter((fact) => !isGiven(fact));
  const typedIn = all.filter((fact) => isGiven(fact) && !fact.now).map(keyOf);
  /** Without one's own the made-up one comes back. On which pages, the server says once it is stored. */
  const again = missing.filter(({ now }) => now).map(({ what, text }): Left => ({ what, text, pageId: null, nodeId: null, holds: true }));
  /** What stays of the example with the facts that are typed now. */
  const pages = start.pages.map((page) => ({ ...page, left: [...page.left.filter((row) => !typedIn.includes(keyOf(row))), ...again] }));
  const front = home(pages);
  // Once visitors read some pages, only the home page and what its buttons lead to are meant for sure.
  const chosen = pages.filter((page) => picked[page.id] ?? (!page.held && (!start.begun || page === front || front?.leads.includes(page.id)) && !page.left.some(({ holds }) => holds)));
  const others = pages.filter((page) => !chosen.includes(page));
  const nameOf = (page: StartPage) => (page.title || page.slug) + (page.language ? ` (${page.language})` : '');
  /** Among other pages in a sentence. The home page has the name of the site. */
  const inText = (page: StartPage) => (page === front ? t('pages.start.the_home') : nameOf(page));
  const dead = others.filter(({ id }) => chosen.some(({ leads }) => leads.includes(id))).map(inText);
  const ours = leftOn(chosen);
  const around = leftOn(start.pages).filter(({ pageId }) => !pageId);

  /** The header and the footer have no draft. Once visitors read them, somebody else may have to approve it. */
  const send = async (change: object) => (await withApproval('edit', { siteId, kind: 'site.details', change }, (headers) =>
    request<StartState>(base + '/facts', { method: 'POST', body: change, headers, keepalive: true })))?.value;
  /** The field shows what is stored again, unless somebody typed on meanwhile. */
  function forget(key: string, sent: string) {
    const { [key]: now, ...rest } = typed.current;
    if (now?.trim() === sent) write(rest);
  }
  const note = (key: string, saving?: Saving) => mark(({ [key]: _, ...was }) => (saving ? { ...was, [key]: saving } : was));
  /** Whoever leaves a field has said what belongs there. */
  function save(fact: (typeof all)[number]) {
    const key = keyOf(fact);
    const sent = typed.current[key]?.trim();
    if (sent === undefined) return;
    const now = isOwn(fact, sent) ? sent : '';
    errors.clear();
    if (now === fact.now) return forget(key, sent);
    note(key, 'saving');
    queue.current = queue.current.then(async () => {
      try {
        const next = await send({ facts: [{ what: fact.what, was: fact.text, now }] });
        if (next) set(next);
        forget(key, sent);
        note(key, next && 'saved');
      } catch (cause) {
        note(key);
        refuse(key);
        errors.fail(cause);
      }
    });
  }
  const showMap = (map: boolean) => {
    queue.current = queue.current.then(() => send({ map }).then((next) => next && set(next), errors.fail));
  };

  async function run(act: () => Promise<void>) {
    if (working.current) return;
    working.current = true;
    wait(true);
    errors.clear();
    block(undefined);
    try {
      await act();
    } catch (cause) {
      // The one of several pages that cannot go online yet.
      if (cause instanceof RequestError && typeof cause.body.id === 'string') {
        const { id } = cause.body;
        block({ id, message: messageOf(cause) });
        // Somebody looks at it on its own page and publishes it there. The others can go now.
        if (cause.code === 'look_first') pick((was) => ({ ...was, [id]: false }));
        await request<StartState>(base).then(set, () => {});
      } else errors.fail(cause);
    }
    working.current = false;
    wait(false);
  }
  const undo = () => run(async () => {
    await queue.current;
    const change = { id: start.filled!.id };
    const done = await withApproval('edit', { siteId, kind: 'site.details.undo', change }, (headers) =>
      request<StartState & { kept: number }>(base + '/undo', { method: 'POST', body: change, headers }));
    if (!done) return;
    const { kept, ...next } = done.value;
    write({});
    mark({});
    set(next);
    announce(kept ? t('pages.start.undone_but', { count: kept }) : t('pages.start.undone'));
  });
  const publish = () => run(async () => {
    const ids = chosen.map((page) => page.id);
    // What the button says while it is pressed. The server refuses when more
    // than this is still of the example, such as a detail that another tab took back.
    const example = ours.map(({ text, what }) => ({ text, what }));
    // The last field is stored by leaving it, right before this. What was
    // refused is asked again, and nothing goes online without it.
    await queue.current;
    if (Object.keys(typed.current).length) {
      all.forEach(save);
      await queue.current;
      if (Object.keys(typed.current).length) return;
    }
    const main = front && ids.includes(front.id) ? front.id : ids[0];
    const went = await withApproval('publish', { siteId, kind: 'pages.publish', targetId: main, change: { ids, example }, drafts: ids, sent: () => tell(true) }, (headers) =>
      request(`/pages/${encodeURIComponent(main)}/publish`, { method: 'POST', headers, body: { with: ids.filter((id) => id !== main), example } }));
    if (went) changed();
  });
  const firstEmpty = () => form.current!.querySelectorAll<HTMLInputElement>('.start-facts input')[all.indexOf(missing[0])]?.focus();

  /** Nothing is ticked: to the first page, with what is made up on it. */
  const toPages = () => {
    const first = list.current!.querySelector('li')!;
    first.querySelectorAll('details').forEach((each) => (each.open = true));
    first.querySelector('input')?.focus();
  };

  const several = (fact: Sample) => all.filter(({ what }) => what === fact.what).length > 1;
  const steps = all.length > 0 || start.filled !== null;
  const asks = !chosen.length && missing.length > 0;
  return (
    <section class="start" aria-labelledby="start-title">
      <div>
        <h2 id="start-title">{t('pages.start.title')}</h2>
        {steps && (
          <form class="start-step" ref={form} onSubmit={(e) => { e.preventDefault(); all.forEach(save); }}>
            <h3><span aria-hidden="true">1</span> {t('pages.start.facts')}</h3>
            {all.length > 0 && <>
              <p>{t('pages.start.facts_hint')}</p>
              <div class="start-facts">
                {all.map((fact) => {
                  const key = keyOf(fact);
                  const id = `fact-${key.replace(/\W+/g, '-')}`;
                  const at = refused === key ? 'facts.0' : '';
                  return (
                    <div key={key}>
                      <span class="start-label">
                        <label for={id}>{several(fact) ? t('pages.start.instead_of', { name: factName(fact.what), text: fact.text }) : factName(fact.what)}</label>
                        <span role="status">{state[key] === 'saving' ? t('pages.start.saving') : state[key] === 'saved' && typing[key] === undefined ? t('pages.start.saved') : ''}</span>
                      </span>
                      <Input id={id} value={valueOf(fact)} maxLength={200} inputMode={fact.what === 'mail' ? 'email' : fact.what === 'phone' ? 'tel' : 'text'}
                        onInput={(e) => write({ ...typed.current, [key]: e.currentTarget.value })} onBlur={() => save(fact)} {...errors.at(at, `${id}-was`)} />
                      <small id={`${id}-was`}>{t('pages.start.example', { text: fact.text })}</small>
                      {errors.note(at)}
                    </div>
                  );
                })}
              </div>
              {start.map && all.some((fact) => fact.what === 'address' && valueOf(fact).trim()) && (
                <label class="start-map"><input type="checkbox" checked={start.mapOn} disabled={busy} onChange={(e) => showMap(e.currentTarget.checked)} /> {t('pages.start.map')}</label>
              )}
            </>}
            {/* Its room is there from the start: nothing moves away under somebody who presses the button below. */}
            <p class="start-filled" role="status">
              {start.filled && <>{t('pages.start.filled', { count: start.filled.places })} <Button variant="ghost" disabled={busy} onClick={() => void undo()}>{t('pages.start.undo')}</Button></>}
            </p>
          </form>
        )}
        <div class="start-step">
          <h3>{steps && <span aria-hidden="true">2</span>} {t('pages.start.pages')}</h3>
          {pages.some((page) => page.left.some(({ holds }) => holds)) && <p>{t('pages.start.pages_hint')}</p>}
          {LANGUAGE !== 'en' && start.inEnglish && <p>{t('pages.start.in_english')}</p>}
          <ul class="start-pages" ref={list}>
            {pages.map((page) => (
              <li key={page.id}>
                <label>
                  <input type="checkbox" aria-label={nameOf(page)} aria-describedby={`start-${page.id}`} checked={chosen.includes(page)} disabled={busy}
                    onChange={(e) => pick({ ...picked, [page.id]: e.currentTarget.checked })} />
                  <span>
                    <strong>{nameOf(page)}</strong>{page === front && <span class="start-home">{t('pages.start.is_home')}</span>}
                    <small id={`start-${page.id}`}>{page.held ? t('pages.start.held') : stateOf(page)}</small>
                  </span>
                </label>
                {can('edit') && <Places rows={placesOf(page).filter((row) => !again.includes(row))} name={nameOf(page)} />}
              </li>
            ))}
          </ul>
          {around.map((one) => <p key={one.text}>{t('pages.start.every_page', { text: one.text })} {can('manageAppearance') && <a href={placeUrl(one)}>{t('pages.start.change')}</a>}</p>)}
          {start.more && <p>{t('pages.start.more')}</p>}
          {start.exampleItems > 0 && <p>{t('pages.start.examples', { count: start.exampleItems })}</p>}
          {blocked && <Problem>{blocked.message} <a href={`?page=${encodeURIComponent(blocked.id)}`}>{t('pages.start.open_page')}</a></Problem>}
          {errors.rest()}
          {ours.length > 0 && (
            <p class="start-ours">
              {ours.some(({ holds }) => holds) ? t('pages.start.look_made_up') : t('pages.start.look')}{' '}
              <a href={`/api/editor/pages/${encodeURIComponent((chosen.find((page) => page === front) ?? chosen[0]).id)}/preview`} target="_blank" rel="noopener">{t('pages.start.see')}</a>
            </p>
          )}
          <div class="start-go">
            <Button variant="primary" disabled={busy} onClick={() => (asks ? firstEmpty() : chosen.length ? void publish() : toPages())}>
              {busy ? t('pages.start.busy') : chosen.length ? goLabel(chosen.map(inText), ours) : asks ? firstPut(missing) : t('pages.start.choose')}
            </Button>
            {sent && <p role="status">{t('pages.start.sent')}</p>}
            <p>
              {!chosen.length ? (asks ? '' : t('pages.start.choose_hint'))
                : front && !chosen.includes(front) ? t('pages.start.no_home')
                : dead.length ? t('pages.start.dead', { list: listed(dead) })
                : others.length === 1 ? t('pages.start.later_one', { title: inText(others[0]) })
                : others.length ? t('pages.start.later') : ''}
            </p>
          </div>
        </div>
      </div>
      {front && <a class="start-look" href={`?page=${encodeURIComponent(front.id)}`} aria-label={t('pages.start.open_home')}><Thumbnail key={JSON.stringify([start.own, start.mapOn])} page={front} /></a>}
    </section>
  );
}

/** What on this page is not the owner's, each with the way to its place. */
function Places({ rows: rest, name }: { rows: Left[]; name: string }) {
  const [open, show] = useState(false);
  if (!rest.length) return null;
  const price = rest.find(({ what }) => what === 'price');
  return (
    <>
      {price && <a class="start-prices" href={placeUrl(price)}>{t('pages.start.own_prices')}</a>}
      <details onToggle={(e) => show(e.currentTarget.open)}>
        <summary>{open ? t('pages.start.hide') : t('pages.start.read')}<span class="sr-only">: {name}</span></summary>
        <ul>{rest.map((one) => <li key={`${one.nodeId} ${one.what} ${one.text}`}><a href={placeUrl(one)}>{leftName(one)}</a></li>)}</ul>
      </details>
    </>
  );
}
