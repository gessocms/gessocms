/** What an app suggests, page by page, and the decision of a person. Opening it contacts nobody. */
import type { ComponentChildren } from 'preact';
import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { Icon } from '../collections/Icon';
import { sinceText, type Collection } from '../collections/model';
import { useNames } from '../look/site';
import { withApproval } from '../pages/approvals';
import { deskChanged } from '../pages/deskChanged';
import { tabUrl } from '../pages/settingsTabs';
import { can } from '../state/role';
import type { Node } from '../state/types';
import { Button } from '../ui/controls';
import { Badge, Skeleton } from '../ui/kit';
import { LoadError, Problem, useLoaded } from '../ui/loaded';
import { follow } from '../ui/route';
import { Screen } from '../ui/Screen';
import { shortDay } from '../ui/time';
import { useUnsaved } from '../ui/unsaved';
import {
  answer, atOnce, byHost, clashText, describeParts, discard, editUrl, forecast, howMuch, isLoaded, isOnline, isOpen, isStale, isTouched, keep, keepable, leaveOut, loadPicture, movedFields, ofSite, onlyClashes,
  publishable, publishBack, publishDrafts, readSides, readSuggestion, reopen, stops, takeBack, whereItStands, yours, type Brought, type Clashing, type Doc, type Lead, type Outcome, type Suggestion,
} from './model';
import { Beside, Rows, rowsOf } from './Rows';
import { Load, Sides } from './Sides';
import './review.css';
import { t } from '../words';

const SPARK = 'M12 3q0 9 9 9-9 0-9 9 0-9-9-9 9 0 9-9z';
const CHECK = 'M5 12.5l4.5 4.5L19 7.5';
/** Addresses of one other site that are listed at once. The site itself always is. */
const FEW = 3;

const KINDS: Record<Doc['kind'], string> = {
  page: t('pages.home.page'), part: t('pages.home.part'), template: t('publish.things.design'), item: t('pages.home.post'),
  media: t('suggest.part.file'), site: t('suggest.part.site'),
};
const LEADS: Record<Lead['what'], string> = {
  link: t('suggest.outside.link'), embed: t('suggest.outside.embed'), picture: t('suggest.outside.picture'), redirect: t('suggest.outside.redirect'),
};
const LACKS: Record<NonNullable<Doc['lacks']>, string> = {
  design: t('suggest.lacks.design'), publish: t('suggest.lacks.publish'), delete: t('suggest.lacks.delete'), approval: t('suggest.lacks.approval'),
  room: t('suggest.lacks.room'),
};
const AT_ONCE: Record<NonNullable<Doc['atOnce']>, string> = {
  online: t('suggest.at_once.online'), review: t('suggest.at_once.review'), reason: t('suggest.at_once.reason'),
};
/** Somebody changed the same place after the app had read it. Both texts, before anybody decides. */
function Since({ doc, app, field, children }: { doc: Doc; app: string; field: (key: string) => string; children?: ComponentChildren }) {
  const who = doc.since ?? t('pages.waiting.somebody');
  return (
    <div class="review-since">
      <p><strong>{t('suggest.since.title', { who, app })}</strong> {doc.rest ? t('suggest.since.rest', { who }) : t('suggest.since.only', { who })}</p>
      {describeParts(movedFields(doc)).map((part) => (
        <div key={part.what}>
          <h4>{part.what}</h4>
          <Beside left={t('suggest.since.theirs', { who })} right={t('suggest.since.suggested', { app })} row={{ what: '', before: part.now ?? '', after: part.after }} />
        </div>
      ))}
      {doc.clashes.map((clash) => {
        const row = { what: '', before: clashText(clash.current), after: clashText(clash.suggested) };
        return (
          <div key={clash.node + clash.field}>
            {clash.field && field(clash.field) && <h4>{field(clash.field)}</h4>}
            {clash.gone ? <p>{t('suggest.since.gone', { who })}</p>
              : <Beside left={t('suggest.since.theirs', { who })} right={t('suggest.since.suggested', { app })} row={row} />}
          </div>
        );
      })}
      {children}
    </div>
  );
}

/** A file that comes with the suggestion, or how it will come. */
function File({ file, app, pictures }: { file: Brought; app: string; pictures: Readonly<Record<string, string>> }) {
  const src = file.path ?? (file.url ? pictures[file.url] : undefined);
  if (src && (!file.path || /\.(jpe?g|png|webp|gif|avif|svg)$/.test(src))) return <img class="review-file" src={src} alt="" />;
  if (file.path) return <p><a href={file.path} target="_blank" rel="noopener">{t('suggest.file.open')}</a></p>;
  return <p>{file.url ? t('suggest.file.loads') : t('suggest.file.awaited', { app })}</p>;
}

/** What to do with some pages. `place`: only with what this names on the page. */
type Decide = (what: 'keep' | 'discard' | 'replace' | 'reopen' | 'undo', docs: Doc[], place?: string) => void;

function Card({ siteId, set, doc, collections, alone, busy, decide, outcome, stays, pictures, load }: {
  siteId: string;
  set: Suggestion;
  doc: Doc;
  collections: Collection[];
  /** The buttons above every page are about this one. */
  alone: boolean;
  busy: boolean;
  decide: Decide;
  outcome?: Outcome;
  /** Why it would stay a draft. Empty when it would go online, absent as long as nobody knows. */
  stays?: string;
  pictures: Readonly<Record<string, string>>;
  load: (url: string) => Promise<void>;
}) {
  const box = useRef<HTMLElement>(null);
  const open = isOpen(doc) && set.state === 'open';
  const [near, come] = useState(false);
  const [drawn, draw] = useState(false);
  // One page after the other, as somebody comes to it.
  useEffect(() => {
    if (!doc.edited) return;
    const watch = new IntersectionObserver(([entry]) => entry.isIntersecting && come(true), { rootMargin: '400px' });
    watch.observe(box.current!);
    return () => watch.disconnect();
  }, [doc.edited]);
  const { value: read, error, reload } = useLoaded(async (signal) => (near ? readSides(siteId, set.id, doc, signal) : undefined), [near, open && [doc.revision, set.seen]]);
  // What was read before stays while it is read again.
  const last = useRef(read);
  if (read) last.current = read;
  const value = read ?? last.current;
  const rows = useMemo(() => rowsOf(doc, value, collections), [doc, value, collections]);
  const names = useNames(rows.some(({ css }) => css) ? siteId : undefined);
  const trash = doc.parts.some(({ kind }) => kind === 'trash');
  const files = useMemo(() => set.docs.flatMap(({ file }) => file ?? []), [set.docs]);
  const page = value && 'root' in value.after && !onlyClashes(doc) ? value : undefined;
  const href = doc.status === 'undone' || doc.trashed ? undefined : editUrl(doc);
  const field = (key: string) => collections.find(({ id }) => id === doc.collectionId)?.fields.find((one) => one.key === key)?.name ?? '';
  const heading = `change-${doc.id}-${doc.status}`;
  /** Where the panel that publishes it opens. */
  const panel = href && href + '&review=1';
  const go = doc.kind === 'item' ? follow : undefined;
  const mayPublish = set.can.publish && can('publish');
  const [mine] = yours(doc);
  const decides = open && set.can.decide;
  const name = doc.kind === 'site' ? t('suggest.part.whole_site') : doc.title || t('pages.home.untitled');
  const several = decides && !doc.trashed && new Set(Object.values(doc.places ?? {})).size > 1;
  const does = (label: string, what: Parameters<Decide>[0], quiet = false) =>
    <Button variant={quiet ? 'ghost' : 'secondary'} disabled={busy} aria-label={`${label}: ${name}`} onClick={() => decide(what, [doc])}>{label}</Button>;
  return (
    <article class="review-doc" ref={box} aria-labelledby={heading} tabIndex={-1} data-open={open || undefined}>
      <header>
        <div>
          <h2 id={heading}>{href ? <a href={href} onClick={go}>{name}</a> : name}</h2>
          <p>{(doc.kind === 'site' && ofSite(doc)) || KINDS[doc.kind]}{doc.kind !== 'site' && doc.address && ` · ${doc.address}`}{doc.draft && !isOnline(doc) && ` · ${t('suggest.new')}`}</p>
        </div>
        {decides && !alone && (
          <div class="review-does">
            {does(t('suggest.discard'), 'discard', true)}
            {!doc.lacks && !doc.trashed && !onlyClashes(doc) && does(t('suggest.keep'), 'keep')}
          </div>
        )}
        {!alone && doc.status === 'kept' && doc.undo && !(set.can.undo && !set.can.decide && set.docs.filter(({ status }) => status === 'kept').length === 1) && does(t('suggest.undo.button'), 'undo', true)}
        {!alone && doc.status === 'undone' && set.can.reopen && does(t('suggest.reopen'), 'reopen', true)}
        {doc.still ? <Badge tone="warn">{t('suggest.did.still')}</Badge> : isOnline(doc) ? <Badge tone="good">{t('suggest.did.online')}</Badge>
          : doc.status === 'kept' ? <Badge tone="good">{t('suggest.did.kept')}</Badge>
          : doc.status === 'undone' || !open ? <Badge>{t('suggest.did.not')}</Badge> : null}
      </header>
      {doc.still && <p class="review-why review-warn">{outcome?.why ? t('suggest.publish.not_back', { why: outcome.why }) : t('suggest.still')}</p>}
      {outcome && !outcome.online && !doc.still && !isOnline(doc) && <p class="review-why" role="status">{t('suggest.publish.not', { why: outcome.why ?? '' })}</p>}
      {(doc.still || (doc.status === 'kept' && doc.standing && !isOnline(doc))) && !trash && <>
        {doc.draft && <p class="review-why">{t('suggest.stays_draft')}</p>}
        <p class="review-does">
          {!doc.still && <a class="g-button g-button--secondary" href={href} onClick={go}>{t('suggest.open_page')}</a>}
          {mayPublish && <a class="g-button g-button--secondary" href={editUrl(doc) + '&review=1'} onClick={go}>{outcome ? t('suggest.publish.look') : t('suggest.publish.button')}</a>}
        </p>
      </>}
      {open && <>
        {trash && <p class="review-trash">{t('suggest.trash')}</p>}
        {doc.trashed && <p class="review-why review-warn">{t('suggest.trashed')}</p>}
        {decides && doc.lacks ? <p class="review-why">{LACKS[doc.lacks]}</p>
          : decides && doc.atOnce && <p class="review-why review-warn">{AT_ONCE[doc.atOnce]}</p>}
        {doc.problems.length > 0 && <div class="review-fix"><h3>{t('suggest.problems')}</h3><ul>{doc.problems.map((one) => <li key={one}>{one}</li>)}</ul></div>}
        {stays ? <p class="review-why">{t('suggest.stops.title', { why: stays })}</p>
          : stays === '' && <>
            <p class="review-why">{t('suggest.goes')}</p>
            {mine && <p class="review-why review-warn">{t('suggest.also_yours', { when: sinceText(mine.at) })} <a class="content-link" href={panel} onClick={go}>{t('suggest.see')}</a></p>}
          </>}
        {doc.file && <File file={doc.file} app={set.app} pictures={pictures} />}
        {isTouched(doc) && (
          <Since doc={doc} app={set.app} field={field}>
            {set.can.decide && !doc.lacks && <Button disabled={busy} onClick={() => decide('replace', [doc])}>{t('suggest.since.replace', { app: set.app })}</Button>}
          </Since>
        )}
      </>}
      {error && <LoadError retry={reload}>{error}</LoadError>}
      {doc.edited && !value && !error && <Skeleton label={t('suggest.sides.loading')} />}
      <Rows rows={rows} names={names} groups={doc.places} sides={open ? undefined : [t('panels.suggestion.before'), t('suggest.then')]}
        action={several ? (group, what) => (
          <Button variant="ghost" disabled={busy} aria-label={`${t('suggest.discard')}: ${what}`} onClick={() => decide('discard', [doc], group)}>{t('suggest.discard')}</Button>
        ) : undefined} />
      {open && page && <Button variant="ghost" class="review-look" aria-expanded={drawn} onClick={() => draw(!drawn)}>{drawn ? t('suggest.sides.hide') : t('suggest.sides.show')}</Button>}
      {open && page && drawn && <Sides siteId={siteId} pageId={doc.id} before={(page.before as { root: Node } | null)?.root ?? null} after={(page.after as { root: Node }).root} pictures={pictures} files={files} load={load} />}
    </article>
  );
}

/** Every new address that leads away from the site, in full. */
function Outside({ set, pictures, load }: { set: Suggestion; pictures: Readonly<Record<string, string>>; load: (url: string) => Promise<void> }) {
  const { outside, docs } = set;
  if (!outside.length) return <p class="review-inside"><Icon path={CHECK} /> {t('suggest.outside.none')}</p>;
  const count = outside.length;
  const title = (id: string) => docs.find((doc) => doc.id === id)?.title;
  return (
    <section class="review-outside" aria-labelledby="outside">
      {/* A redirect sends people to another place, which may be a page of the site. */}
      <h2 id="outside">{outside.some(({ what }) => what === 'redirect') ? t('suggest.outside.title_look', { count }) : t('suggest.outside.title', { count })}</h2>
      <ul>
        {byHost(outside).map(({ name, leads }) => {
          const all = leads.map(({ what, url, of, shown }) => (
            <li key={what + url + of}>
              <div><small>{LEADS[what]}{docs.length > 1 && title(of) && ` · ${title(of)}`}</small><code>{shown}</code></div>
              {what === 'picture' && (pictures[url] ? <img src={pictures[url]} alt="" /> : <Load url={url} load={() => load(url)} />)}
              {what === 'embed' && /^https:\/\//.test(url) && <a class="g-button g-button--secondary" href={url} target="_blank" rel="noopener noreferrer">{t('suggest.outside.open')}</a>}
            </li>
          ));
          return leads.length <= FEW ? all
            : <li key={name}><details><summary><code>{name}</code> <span>{t('suggest.outside.many', { count: leads.length })}</span></summary><ul>{all}</ul></details></li>;
        })}
      </ul>
    </section>
  );
}

function Replies({ siteId, set, changed }: { siteId: string; set: Suggestion; changed: (next: Suggestion) => void }) {
  const [open, show] = useState(false);
  const [text, write] = useState('');
  const [busy, wait] = useState(false);
  const [failed, fail] = useState('');
  const { done } = useUnsaved(!!text.trim());
  const send = async (event: Event) => {
    event.preventDefault();
    if (busy || !text.trim()) return;
    wait(true);
    fail('');
    try {
      const next = await answer(siteId, set.id, text.trim());
      done();
      write('');
      show(false);
      changed(next);
    } catch (cause) {
      fail(messageOf(cause));
    } finally {
      wait(false);
    }
  };
  if (!set.replies.length && !set.can.reply) return null;
  return (
    <section class="review-replies" aria-label={t('suggest.reply.title')}>
      {set.replies.length > 0 && (
        <ul>
          {set.replies.map(({ id, name, body, createdAt }) => (
            <li key={id}><small><bdi>{name ?? t('pages.Threads.former_member')}</bdi> · {sinceText(createdAt)}</small><p>{body}</p></li>
          ))}
        </ul>
      )}
      {set.can.reply && (open ? (
        <form onSubmit={send}>
          <label for="reply">{t('suggest.reply.to', { app: set.app })}</label>
          <textarea id="reply" class="g-input" rows={3} maxLength={1000} value={text} aria-describedby="reply-help" ref={(box) => { if (box && !text) box.focus(); }}
            onInput={(event) => write(event.currentTarget.value)} />
          <small id="reply-help">{t('suggest.reply.help', { app: set.app })}</small>
          {failed && <span class="field-error" role="alert">{failed}</span>}
          <div class="review-does">
            <Button type="submit" variant="primary" disabled={busy || !text.trim()}>{t('suggest.reply.send')}</Button>
            <Button variant="ghost" onClick={() => { write(''); show(false); }}>{t('suggest.reply.cancel')}</Button>
          </div>
        </form>
      ) : <Button onClick={() => show(true)}>{t('suggest.reply.to', { app: set.app })}</Button>)}
    </section>
  );
}

/** Why each of these pages would stay a draft, asked one after the other. */
function useForecast(siteId: string, set: Suggestion | undefined, wanted: boolean) {
  const [asked, tell] = useState<Record<string, string>>({});
  // What somebody has decided about one page leaves the answer about the others.
  const known = useRef(asked);
  known.current = asked;
  const keyOf = (doc: Doc) => JSON.stringify(doc);
  const docs = set && wanted ? publishable(set.docs) : [];
  const open = docs.filter((doc) => !stops(doc)).map(keyOf).join();
  useEffect(() => {
    const request = new AbortController();
    void (async () => {
      for (const doc of docs) {
        const key = keyOf(doc);
        if (stops(doc) || known.current[key] !== undefined) continue;
        const why = await forecast(siteId, set!.id, doc, request.signal);
        if (request.signal.aborted) return;
        tell((old) => ({ ...old, [key]: why }));
      }
    })();
    return () => request.abort();
  }, [open]);
  return {
    docs,
    of: (doc: Doc): string | undefined => (docs.includes(doc) ? stops(doc) || asked[keyOf(doc)] : undefined),
    forget: () => tell({}),
  };
}

const now = () => new AbortController().signal;

export function Review({ siteId, id, collections }: { siteId: string; id: string; collections: Collection[] }) {
  const { value: set, error, reload, set: take } = useLoaded((signal) => readSuggestion(siteId, id, signal), [siteId, id]);
  const [busy, wait] = useState('');
  const [problem, fail] = useState('');
  const [outcomes, say] = useState<Record<string, Outcome>>({});
  const [pictures, picture] = useState<Record<string, string>>({});
  /** What was taken back just now, and whether it can be put back as it was. */
  const [taken, took] = useState<{ docs: Doc[]; whole: boolean; publish: boolean }>();
  const decides = !!set && set.state === 'open' && set.can.decide;
  const ahead = useForecast(siteId, set, decides && set.can.publish && can('publish'));
  /** Where the keyboard goes on, once what somebody decided is on screen. */
  const next = useRef<() => void>(undefined);
  useEffect(() => {
    if (!busy) next.current?.();
    next.current = undefined;
  }, [busy]);
  const back = { label: t('pages.settingsTabs.overview'), href: tabUrl('Overview'), onClick: follow };
  if (!set) {
    return <Screen title={t('suggest.title')} back={back}>{error ? <LoadError retry={reload}>{error}</LoadError> : <Skeleton rows label={t('suggest.loading')} />}</Screen>;
  }

  /** The button is often gone with what it decided about. */
  const goOn = (from: HTMLElement | null, card: number, button: number) => {
    if (document.activeElement && document.activeElement !== document.body) return;
    // It was only out of use as long as the server was asked.
    if (from?.isConnected && from !== document.body) return from.focus({ preventScroll: true });
    const cards = [...document.querySelectorAll<HTMLElement>('.review-doc')];
    const here = button < 0 ? undefined : cards[card];
    const to = here?.querySelectorAll<HTMLElement>('.change-rows .g-button')[button]
      ?? here ?? cards.find((one, at) => at >= card && one.dataset.open) ?? cards.find((one) => one.dataset.open);
    // Some browsers give a pressed button no focus: then nothing moves.
    if (!to || !from || from === document.body) return document.getElementById('screen')?.focus({ preventScroll: true });
    to.focus();
  };
  const run = async (name: string, work: () => Promise<void>) => {
    if (busy) return;
    const from = document.activeElement as HTMLElement | null;
    const its = from?.closest<HTMLElement>('.review-doc');
    const card = its ? [...document.querySelectorAll('.review-doc')].indexOf(its) : 0;
    const button = its ? [...its.querySelectorAll('.change-rows .g-button')].indexOf(from!) : -1;
    wait(name);
    fail('');
    took(undefined);
    try {
      await work();
      deskChanged();
    } catch (cause) {
      fail(messageOf(cause));
      // What is on screen is not what is there any more.
      if (isStale(cause)) {
        ahead.forget();
        await readSuggestion(siteId, id, now()).then(take, () => {});
      }
    } finally {
      next.current = () => goOn(from, card, button);
      wait('');
    }
  };
  /** A text of a person stays, unless somebody chose the other one for this very page. */
  const kept = async (docs: Doc[], replace = false, of = set) => {
    const clashes = Object.fromEntries(docs.filter(isTouched).map((doc): [string, Clashing] => [doc.id, replace ? { replace: doc.revision } : 'leave']));
    // Something that visitors see at once can need the reason of an owner.
    return (await withApproval('edit', null, (headers) => keep(siteId, of, docs, clashes, headers)))?.value;
  };
  const fresh = async () => take(await readSuggestion(siteId, id, now()));
  const undo = (docs: Doc[] | undefined, publish = false) => void run('undo', async () => {
    const gone = (docs ?? set.docs).filter(({ status, undo }) => status === 'kept' && undo !== false);
    const next = (await withApproval('edit', null, (headers) => takeBack(siteId, id, docs, headers)))?.value;
    if (!next) return;
    take(next);
    // With something of the same page that nobody kept, nobody could tell afterwards which was which.
    took({ docs: gone, publish, whole: gone.every((doc) => set.docs.filter((one) => one.id === doc.id).length === 1) });
    say({});
    if (!publish) return;
    say(await publishBack(next.docs.filter(({ still }) => still)));
    await fresh();
  });
  /** Taking it back was a mistake. */
  const redo = ({ docs, publish }: NonNullable<typeof taken>) => void run('redo', async () => {
    const mine = (doc: Doc) => docs.some((one) => one.id === doc.id);
    const open = await reopen(siteId, id, docs);
    take(open);
    const next = await kept(open.docs.filter((doc) => isOpen(doc) && mine(doc)), false, open);
    if (!next) return;
    take(next);
    if (!publish) return;
    say(await publishDrafts(next.docs.filter((doc) => doc.status === 'kept' && mine(doc))));
    await fresh();
  });
  const decide: Decide = (what, docs, place) => what === 'undo' ? undo(docs) : void run(what, async () => {
    const next = place ? await leaveOut(siteId, set, docs[0]!, [place])
      : what === 'discard' ? await discard(siteId, set, docs) : what === 'reopen' ? await reopen(siteId, id, docs) : await kept(docs, what === 'replace');
    if (next) take(next);
  });
  const load = async (url: string) => {
    const data = await loadPicture(siteId, id, url);
    picture((old) => ({ ...old, [url]: data }));
  };

  const open = set.docs.filter(isOpen);
  const good = keepable(set.docs);
  const alone = set.docs.length === 1;
  const known = ahead.docs.map(ahead.of);
  const online = known.filter((why) => why === '').length;
  const asking = known.includes(undefined);
  const at = atOnce(good);
  const parts = [at.count && t('suggest.at_once.names', { names: at.names, count: at.count }), at.gone && t('suggest.at_once.gone', { count: at.gone })].filter((one) => typeof one === 'string');
  const what = parts.length > 1 ? t('suggest.at_once.and', { one: parts[0]!, other: parts[1]! }) : parts[0] ?? '';
  // A new page stays as it is when a suggestion is taken back.
  const isPublic = set.docs.some((doc) => isOnline(doc) && doc.standing && !doc.draft);
  const publishes = online > 0 || asking;
  const actions: ComponentChildren = decides ? <>
    {(alone || open.length > 1) && <>
      <Button variant="ghost" disabled={!!busy} onClick={() => void run('discard', async () => take(await discard(siteId, set)))}>{alone ? t('suggest.discard') : t('suggest.discard_all')}</Button>
      {good.length > 0 && <Button variant={publishes ? 'secondary' : 'primary'} aria-busy={busy === 'keep'} disabled={!!busy} onClick={() => decide('keep', good)}>{what
        ? alone ? t('suggest.at_once.keep', { what }) : t('suggest.at_once.keep_all', { what })
        : alone ? t('suggest.keep') : t('suggest.keep_all')}</Button>}
    </>}
    {publishes && <Button variant="primary" aria-busy={busy === 'publish' || asking} disabled={!!busy || asking} onClick={() => void run('publish', async () => {
      const next = await kept(good);
      if (!next) return;
      take(next);
      say(await publishDrafts(next.docs.filter((doc) => doc.status === 'kept' && good.some((one) => one.id === doc.id)), good, set.updatedAt));
      await fresh();
    })}>{busy === 'publish' ? t('publish.publishing') : asking || online === known.length ? t('suggest.keep_publish') : t('suggest.keep_some', { count: online, all: known.length })}</Button>}
  </> : set.can.undo ? <>
    <Button disabled={!!busy} onClick={() => undo(undefined)}>{t('suggest.undo.button')}</Button>
    {isPublic && set.can.publish && can('publish') && <Button disabled={!!busy} onClick={() => undo(undefined, true)}>{t('suggest.undo.publish')}</Button>}
  </> : set.can.reopen ? (
    <Button disabled={!!busy} onClick={() => void run('reopen', async () => take(await reopen(siteId, id)))}>{t('suggest.reopen')}</Button>
  ) : set.state === 'open' && set.can.withdraw ? (
    <Button disabled={!!busy} onClick={() => void run('discard', async () => take(await discard(siteId, set)))}>{t('suggest.undo.button')}</Button>
  ) : undefined;
  const tried = Object.values(outcomes);
  const stays = set.docs.some(({ still }) => still);
  const loads = !!busy && !['discard', 'undo'].includes(busy) && !good.every(isLoaded);
  return (
    <Screen class="review" title={set.note || t('suggest.title')} back={back} actions={actions} about={
      <span class="review-by">
        {set.byPerson ? <span class="row-mark" aria-hidden="true">{Array.from(set.app || 'g')[0]!.toUpperCase()}</span>
          : <span class="row-mark row-mark--ai" aria-hidden="true"><Icon path={SPARK} /></span>}
        <span>
          <strong>{t('suggest.by', { app: set.app, when: sinceText(set.updatedAt) })}</strong>{' '}
          {set.byPerson ? null : set.yours ? t('suggest.yours', { app: set.app }) : set.userName && t('suggest.theirs', { who: set.userName, app: set.app })}{' '}
          {set.state === 'open' && <>{open.length === set.docs.length ? t('suggest.untouched') : t('suggest.partly')} <strong>{howMuch(open)}</strong></>}
        </span>
      </span>
    }>
      <div role="status">
        {loads ? <p class="review-over">{t('suggest.file.loading')}</p> : set.state !== 'open' ? !(taken && !busy) && <p class="review-over">{whereItStands(set)}</p>
          : tried.length > 0 && <p class="review-over">{tried.every((one) => one.online) ? t('suggest.publish.all') : t('suggest.publish.some', { count: tried.filter((one) => one.online).length, all: tried.length })}</p>}
        {taken && !busy && (
          <p class="review-over review-taken">
            <span>{stays ? t('suggest.over.still') : t('suggest.undo.done')}{taken.docs.some(({ draft, file }) => draft || file) && ' ' + t('suggest.undo.new_stays')}</span>
            {taken.whole && <Button onClick={() => redo(taken)}>{t('actions.list.undo')}</Button>}
          </p>
        )}
      </div>
      {problem && <Problem>{problem}</Problem>}
      {decides && what && <p class="review-over review-warn">{alone || good.every((doc) => doc.atOnce) ? t('suggest.at_once.title', { what }) : t('suggest.at_once.title_rest', { what })}</p>}
      {set.state === 'open' && <Outside set={set} pictures={pictures} load={load} />}
      {set.docs.map((doc) => (
        <Card key={doc.id + doc.status} siteId={siteId} set={set} doc={doc} collections={collections} alone={alone} busy={!!busy} decide={decide}
          outcome={isOpen(doc) ? undefined : outcomes[doc.id]} stays={doc.lacks ? undefined : ahead.of(doc)} pictures={pictures} load={load} />
      ))}
      {!set.byPerson && <Replies siteId={siteId} set={set} changed={take} />}
      {set.state === 'open' && <p class="review-expires">{t('suggest.expires', { day: shortDay(set.expiresAt) })}</p>}
    </Screen>
  );
}
