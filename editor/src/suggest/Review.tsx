/** What an app suggests, page by page, and the decision of a person. Opening it contacts nobody. */
import type { ComponentChildren } from 'preact';
import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { Icon } from '../collections/Icon';
import { sinceText, type Collection, type Content, type Names } from '../collections/model';
import { describeItem } from '../collections/words';
import { withApproval } from '../pages/approvals';
import { deskChanged } from '../pages/desk';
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
import { describeBlocks, type Detail } from '../versions/describe';
import { shorten, textDiff } from '../versions/textDiff';
import {
  answer, atOnce, byHost, clashText, describeParts, discard, editUrl, howMuch, isLoaded, isOnline, isOpen, isStale, isTouched, keep, keepable, loadPicture, mayGoOnline, movedFields, ofSite, onlyClashes,
  publishDrafts, readSides, readSuggestion, reopen, stops, takeBack, whereItStands, yours, type Brought, type Clashing, type Doc, type Lead, type Outcome, type Sides as Both, type Suggestion,
} from './model';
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
};
const AT_ONCE: Record<NonNullable<Doc['atOnce']>, string> = {
  online: t('suggest.at_once.online'), review: t('suggest.at_once.review'), reason: t('suggest.at_once.reason'),
};
const BLOCK: Record<string, string> = {
  added: t('pages.Changes.added'), removed: t('pages.Changes.removed'), edited: t('pages.Changes.changed'), moved: t('pages.Changes.moved'),
};

/** What the words of a block are called. Its title has them already. */
const WORDS = [t('versions.describe.text'), t('versions.describe.label')];

interface Row extends Detail {
  /** What the block it is about is called. */
  block?: string;
  kind?: string;
  /** What somebody made of it since. It stays like that. */
  now?: string;
  color?: boolean;
}

/** What is different about one page, in words. */
function rowsOf(doc: Doc, both: Both | undefined, collections: Collection[]): Row[] {
  const rows: Row[] = [];
  if (both && 'root' in both.after) {
    const before = both.before as { root: Node } | null;
    const root = both.after.root;
    for (const { title, kind, details } of describeBlocks(before?.root ?? { ...root, children: [] }, root, both.looks)) {
      if (!details.length) rows.push({ what: '', before: '', after: '', block: title, kind });
      details.forEach((detail) => rows.push(WORDS.includes(detail.what) ? { ...detail, what: '', block: title.split(' · ')[0], kind } : { ...detail, block: title, kind }));
    }
  } else if (both) {
    const names: Names = { refs: new Map(both.refs.map((one) => [one.id, one])), media: new Map(both.media.map((one) => [one.id, one])) };
    const fields = collections.find(({ id }) => id === doc.collectionId)?.fields ?? [];
    rows.push(...describeItem(fields, (both.before as Content | null) ?? { slug: '', data: {}, seo: {} }, both.after as Content, names));
  }
  // What is asked about stands beside the text of the other person already.
  const asked = movedFields(doc);
  return [...describeParts(doc.parts.filter((part) => !asked.includes(part))), ...rows];
}

/** One side of a text, with the words marked that go or come. */
function Text({ row, side }: { row: Row; side: 'before' | 'after' }) {
  const value = row[side];
  if (!value) return <em>{t('pages.Changes.nothing')}</em>;
  if (row.image && value.startsWith('/media/') && !value.endsWith('.file')) return <img src={value} alt="" loading="lazy" />;
  if (row.color) return <><span class="review-color" style={{ background: value }} aria-hidden="true" /> {value}</>;
  const mine = side === 'before' ? 'was' : 'now';
  return (
    <>
      {shorten(textDiff(row.before, row.after)).filter(({ kind }) => kind === 'same' || kind === mine).map(({ kind, text }, at) =>
        kind === 'same' ? text : side === 'before' ? <del key={at}>{text}</del> : <ins key={at}>{text}</ins>)}
    </>
  );
}

function Beside({ left, right, row }: { left: string; right: string; row: Row }) {
  return (
    <div class="beside-row">
      <div><small>{left}</small><p><Text row={row} side="before" /></p></div>
      <div><small>{right}</small><p><Text row={row} side="after" /></p></div>
    </div>
  );
}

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

type Decide = (what: 'keep' | 'discard' | 'replace' | 'reopen', docs: Doc[]) => void;

function Card({ siteId, set, doc, collections, alone, busy, decide, outcome, pictures, load }: {
  siteId: string;
  set: Suggestion;
  doc: Doc;
  collections: Collection[];
  /** The buttons above every page are about this one. */
  alone: boolean;
  busy: boolean;
  decide: Decide;
  outcome?: Outcome;
  pictures: Readonly<Record<string, string>>;
  load: (url: string) => Promise<void>;
}) {
  const box = useRef<HTMLElement>(null);
  const open = isOpen(doc) && set.state === 'open';
  const [near, come] = useState(false);
  const [drawn, draw] = useState(false);
  // One page after the other, as somebody comes to it.
  useEffect(() => {
    if (!doc.edited || !open) return;
    const watch = new IntersectionObserver(([entry]) => entry.isIntersecting && come(true), { rootMargin: '400px' });
    watch.observe(box.current!);
    return () => watch.disconnect();
  }, [open, doc.edited]);
  const { value, error, reload } = useLoaded(async (signal) => (near && open ? readSides(siteId, set.id, doc.id, signal) : undefined), [near && open, doc.revision, set.seen]);
  const rows = useMemo(() => rowsOf(doc, value, collections), [doc, value, collections]);
  const trash = doc.parts.some(({ kind }) => kind === 'trash');
  const files = useMemo(() => set.docs.flatMap(({ file }) => file ?? []), [set.docs]);
  const page = value && 'root' in value.after && !onlyClashes(doc) ? value : undefined;
  const href = doc.status === 'undone' ? undefined : editUrl(doc);
  const field = (key: string) => collections.find(({ id }) => id === doc.collectionId)?.fields.find((one) => one.key === key)?.name ?? '';
  const heading = `change-${doc.id}`;
  /** Where the panel that publishes it opens. */
  const panel = href && href + '&review=1';
  const go = doc.kind === 'item' ? follow : undefined;
  const mayPublish = set.can.publish && can('publish');
  const [mine] = yours(doc);
  const held = open && set.can.decide && mayPublish && !doc.lacks ? stops(doc) : '';
  const name = doc.kind === 'site' ? t('suggest.part.whole_site') : doc.title || t('pages.home.untitled');
  return (
    <article class="review-doc" ref={box} aria-labelledby={heading}>
      <header>
        <div>
          <h2 id={heading}>{href ? <a href={href} onClick={go}>{name}</a> : name}</h2>
          <p>{(doc.kind === 'site' && ofSite(doc)) || KINDS[doc.kind]}{doc.kind !== 'site' && doc.address && ` · ${doc.address}`}{doc.draft && !isOnline(doc) && ` · ${t('suggest.new')}`}</p>
        </div>
        {open && set.can.decide && !alone && (
          <div class="review-does">
            <Button variant="ghost" disabled={busy} aria-label={`${t('suggest.discard')}: ${name}`} onClick={() => decide('discard', [doc])}>{t('suggest.discard')}</Button>
            {!doc.lacks && !onlyClashes(doc) && <Button disabled={busy} aria-label={`${t('suggest.keep')}: ${name}`} onClick={() => decide('keep', [doc])}>{t('suggest.keep')}</Button>}
          </div>
        )}
        {doc.status === 'undone' && set.state === 'open' && set.can.reopen
          && <Button disabled={busy} aria-label={`${t('suggest.reopen')}: ${name}`} onClick={() => decide('reopen', [doc])}>{t('suggest.reopen')}</Button>}
        {doc.still ? <Badge tone="warn">{t('suggest.did.still')}</Badge> : isOnline(doc) ? <Badge tone="good">{t('suggest.did.online')}</Badge>
          : doc.status === 'kept' ? <Badge tone="good">{t('suggest.did.kept')}</Badge>
          : doc.status === 'undone' || !open ? <Badge>{t('suggest.did.not')}</Badge> : null}
      </header>
      {doc.still && <p class="review-why review-warn">{t('suggest.still')}</p>}
      {outcome && !outcome.online && !isOnline(doc) && <p class="review-why" role="status">{t('suggest.publish.not', { why: outcome.why ?? '' })}</p>}
      {(doc.still || (doc.status === 'kept' && doc.standing && !isOnline(doc))) && !trash && <>
        {doc.draft && <p class="review-why">{t('suggest.stays_draft')}</p>}
        <p class="review-does">
          {!doc.still && <a class="g-button g-button--secondary" href={href} onClick={go}>{t('suggest.open_page')}</a>}
          {mayPublish && <a class="g-button g-button--secondary" href={editUrl(doc) + '&review=1'} onClick={go}>{outcome ? t('suggest.publish.look') : t('suggest.publish.button')}</a>}
        </p>
      </>}
      {open && <>
        {trash && <p class="review-trash">{t('suggest.trash')}</p>}
        {set.can.decide && doc.lacks ? <p class="review-why">{LACKS[doc.lacks]}</p>
          : set.can.decide && doc.atOnce && <p class="review-why review-warn">{AT_ONCE[doc.atOnce]}</p>}
        {doc.problems.length > 0 && <div class="review-fix"><h3>{t('suggest.problems')}</h3><ul>{doc.problems.map((one) => <li key={one}>{one}</li>)}</ul></div>}
        {held ? <p class="review-why">{t('suggest.stops.title', { why: held })}</p>
          : mayPublish && set.can.decide && mine && <p class="review-why review-warn">{t('suggest.also_yours', { when: sinceText(mine.at) })} <a href={panel}  onClick={go}>{t('suggest.see')}</a></p>}
        {doc.file && <File file={doc.file} app={set.app} pictures={pictures} />}
        {isTouched(doc) && (
          <Since doc={doc} app={set.app} field={field}>
            {set.can.decide && !doc.lacks && <Button disabled={busy} onClick={() => decide('replace', [doc])}>{t('suggest.since.replace', { app: set.app })}</Button>}
          </Since>
        )}
        {error && <LoadError retry={reload}>{error}</LoadError>}
        {doc.edited && !value && !error && <Skeleton label={t('suggest.sides.loading')} />}
        {rows.length > 0 && (
          <ol class="review-rows">
            {rows.map((row, at) => (
              <li key={at}>
                <h3>{row.kind && row.kind !== 'edited' && <span data-kind={row.kind}>{BLOCK[row.kind]}</span>} {[row.block, row.what].filter(Boolean).join(' · ')}</h3>
                {(row.before || row.after) && (row.before ? <Beside left={t('suggest.now')} right={t('suggest.then')} row={row} />
                  : <p class="review-new"><Text row={row} side="after" /></p>)}
                {row.now !== undefined && <p class="review-why">{t('suggest.since.stays', { now: row.now || t('pages.Changes.nothing') })}</p>}
              </li>
            ))}
          </ol>
        )}
        {page && <Button variant="ghost" class="review-look" aria-expanded={drawn} onClick={() => draw(!drawn)}>{drawn ? t('suggest.sides.hide') : t('suggest.sides.show')}</Button>}
        {page && drawn && <Sides siteId={siteId} pageId={doc.id} before={(page.before as { root: Node } | null)?.root ?? null} after={(page.after as { root: Node }).root} pictures={pictures} files={files} load={load} />}
      </>}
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

export function Review({ siteId, id, collections }: { siteId: string; id: string; collections: Collection[] }) {
  const { value: set, error, reload, set: take } = useLoaded((signal) => readSuggestion(siteId, id, signal), [siteId, id]);
  const [busy, wait] = useState('');
  const [problem, fail] = useState('');
  const [outcomes, say] = useState<Record<string, Outcome>>({});
  const [pictures, picture] = useState<Record<string, string>>({});
  const back = { label: t('pages.settingsTabs.overview'), href: tabUrl('Overview'), onClick: follow };
  if (!set) {
    return <Screen title={t('suggest.title')} back={back}>{error ? <LoadError retry={reload}>{error}</LoadError> : <Skeleton rows label={t('suggest.loading')} />}</Screen>;
  }

  const run = async (name: string, work: () => Promise<void>) => {
    if (busy) return;
    wait(name);
    fail('');
    try {
      await work();
      deskChanged();
    } catch (cause) {
      fail(messageOf(cause));
      // What is on screen is not what is there any more.
      if (isStale(cause)) await readSuggestion(siteId, id, new AbortController().signal).then(take, () => {});
    } finally {
      wait('');
      // The button is gone with what it decided about.
      requestAnimationFrame(() => document.activeElement === document.body && document.getElementById('screen')?.focus({ preventScroll: true }));
    }
  };
  /** A text of a person stays, unless somebody chose the other one for this very page. */
  const kept = async (docs: Doc[], replace = false) => {
    const clashes = Object.fromEntries(docs.filter(isTouched).map((doc): [string, Clashing] => [doc.id, replace ? { replace: doc.revision } : 'leave']));
    // Something that visitors see at once can need the reason of an owner.
    return (await withApproval('edit', null, (headers) => keep(siteId, set, docs, clashes, headers)))?.value;
  };
  const decide: Decide = (what, docs) => void run(what, async () => {
    const next = what === 'discard' ? await discard(siteId, set, docs) : what === 'reopen' ? await reopen(siteId, id, docs) : await kept(docs, what === 'replace');
    if (next) take(next);
  });
  const load = async (url: string) => {
    const data = await loadPicture(siteId, id, url);
    picture((old) => ({ ...old, [url]: data }));
  };

  const open = set.docs.filter(isOpen);
  const good = keepable(set.docs);
  const alone = open.length === 1;
  const decides = set.state === 'open' && set.can.decide;
  const publishes = decides && set.can.publish && can('publish') && mayGoOnline(set.docs);
  const now = atOnce(good);
  const parts = [now.count && t('suggest.at_once.names', { names: now.names, count: now.count }), now.gone && t('suggest.at_once.gone', { count: now.gone })].filter((one) => typeof one === 'string');
  const what = parts.length > 1 ? t('suggest.at_once.and', { one: parts[0]!, other: parts[1]! }) : parts[0] ?? '';
  const fresh = async () => take(await readSuggestion(siteId, id, new AbortController().signal));
  // A new page stays as it is when a suggestion is taken back.
  const online = set.docs.filter((doc) => isOnline(doc) && doc.standing && !doc.draft);
  const titles = online.map(({ title }) => title || t('pages.home.untitled')).join(', ');
  const count = online.length;
  const undo = (ask: string, publish: boolean) => confirm(ask) && void run('undo', async () => {
    const next = await withApproval('edit', null, (headers) => takeBack(siteId, id, headers));
    if (!next) return;
    take(next.value);
    say({});
    if (!publish) return;
    say(await publishDrafts(next.value.docs.filter(({ still }) => still)));
    await fresh();
  });
  const actions: ComponentChildren = decides ? <>
    <Button variant="ghost" disabled={!!busy} onClick={() => void run('discard', async () => take(await discard(siteId, set)))}>{alone ? t('suggest.discard') : t('suggest.discard_all')}</Button>
    {good.length > 0 && <Button variant={publishes ? 'secondary' : 'primary'} aria-busy={busy === 'keep'} disabled={!!busy} onClick={() => decide('keep', good)}>{what
      ? alone ? t('suggest.at_once.keep', { what }) : t('suggest.at_once.keep_all', { what })
      : alone ? t('suggest.keep') : t('suggest.keep_all')}</Button>}
    {publishes && <Button variant="primary" aria-busy={busy === 'publish'} disabled={!!busy} onClick={() => void run('publish', async () => {
      const next = await kept(good);
      if (!next) return;
      take(next);
      say(await publishDrafts(next.docs.filter((doc) => doc.status === 'kept' && good.some((one) => one.id === doc.id)), good));
      await fresh();
    })}>{busy === 'publish' ? t('publish.publishing') : t('suggest.keep_publish')}</Button>}
  </> : set.can.undo ? <>
    <Button disabled={!!busy} onClick={() => undo(online.length ? t('suggest.undo.ask_online', { titles, count }) : t('suggest.undo.ask'), false)}>{t('suggest.undo.button')}</Button>
    {online.length > 0 && set.can.publish && can('publish') && <Button disabled={!!busy} onClick={() => undo(t('suggest.undo.ask_publish', { titles, count }), true)}>{t('suggest.undo.publish')}</Button>}
  </> : set.can.reopen ? (
    <Button disabled={!!busy} onClick={() => void run('reopen', async () => take(await reopen(siteId, id)))}>{t('suggest.reopen')}</Button>
  ) : undefined;
  const tried = Object.values(outcomes);
  const loads = !!busy && busy !== 'discard' && !good.every(isLoaded);
  return (
    <Screen class="review" title={set.note || t('suggest.title')} back={back} actions={actions} about={
      <span class="review-by">
        <span class="row-mark row-mark--ai" aria-hidden="true"><Icon path={SPARK} /></span>
        <span>
          <strong>{t('suggest.by', { app: set.app, when: sinceText(set.updatedAt) })}</strong>{' '}
          {set.yours ? t('suggest.yours', { app: set.app }) : set.userName && t('suggest.theirs', { who: set.userName, app: set.app })}{' '}
          {set.state === 'open' && <>{open.length === set.docs.length ? t('suggest.untouched') : t('suggest.partly')} <strong>{howMuch(open)}</strong></>}
        </span>
      </span>
    }>
      <div role="status">
        {loads ? <p class="review-over">{t('suggest.file.loading')}</p> : set.state !== 'open' ? <p class="review-over">{whereItStands(set)}</p>
          : tried.length > 0 && <p class="review-over">{tried.every((one) => one.online) ? t('suggest.publish.all') : t('suggest.publish.some', { count: tried.filter((one) => one.online).length, all: tried.length })}</p>}
      </div>
      {problem && <Problem>{problem}</Problem>}
      {decides && what && <p class="review-over review-warn">{alone || good.every((doc) => doc.atOnce) ? t('suggest.at_once.title', { what }) : t('suggest.at_once.title_rest', { what })}</p>}
      {set.state === 'open' && <Outside set={set} pictures={pictures} load={load} />}
      {set.docs.map((doc) => (
        <Card key={doc.id} siteId={siteId} set={set} doc={doc} collections={collections} alone={alone} busy={!!busy} decide={decide}
          outcome={outcomes[doc.id]} pictures={pictures} load={load} />
      ))}
      <Replies siteId={siteId} set={set} changed={take} />
      {set.state === 'open' && <p class="review-expires">{t('suggest.expires', { day: shortDay(set.expiresAt) })}</p>}
    </Screen>
  );
}
