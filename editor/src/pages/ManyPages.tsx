import { render } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { request } from '../api/request';
import { AlsoDrafts } from '../publish/AlsoDrafts';
import { inParts } from '../collections/parts';
import { along, chosenAtFirst, rememberLeft, worstOf, type NamedDraft, type Planned } from '../publish/checks';
import { loadZone, plannedText } from '../publish/siteZone';
import { can } from '../state/role';
import { Button, Close, Dialog } from '../ui/controls';
import { Skeleton } from '../ui/kit';
import { LoadError, Problem } from '../ui/loaded';
import { Menu } from '../ui/Menu';
import { editorHref } from './activity';
import './many-pages.css';
import { t } from '../words';

export type Deed = 'publish' | 'unpublish' | 'trash';
/** The most that the server takes at once. */
const CHUNK = 100;

/** One of the pages that somebody chose, looked at like a page that goes out alone. */
export interface Chosen extends NamedDraft {
  plan: Planned | null;
  /** Visitors see all of it already. */
  settled: boolean;
}
interface Told {
  chosen: Chosen[];
  drafts: NamedDraft[];
  /** `false` when these are the first translations, and nothing leads to the other languages yet. */
  languages: boolean | null;
}
/** The most names in one sentence. */
const NAMES = 5;
/** Which of the chosen pages are not in the list, by name. */
const listed = (pages: Chosen[]) => {
  const names = pages.slice(0, NAMES).map(({ title }) => title || t('collections.AlsoDrafts.untitled')).join(', ');
  return pages.length > NAMES ? t('brand.names.and_more', { names, count: pages.length - NAMES }) : names;
};
interface Result { id: string; ok: boolean; error?: { message?: string } }
interface Went { done: number; results: Result[]; with: Result[]; more?: boolean }
interface Outcome { done: number; also: number; failed: { id: string; title: string; item: boolean; message: string }[]; left: number; unsure: number }

const post = <T,>(siteId: string, what: string, body: unknown) => request<T>(`/sites/${encodeURIComponent(siteId)}/pages/${what}`, { method: 'POST', body });

async function look(siteId: string, ids: string[]): Promise<Told> {
  const out: Told = { chosen: [], drafts: [], languages: null };
  for (let at = 0; at < ids.length; at += CHUNK) {
    const part = await post<Told>(siteId, 'drafts', { ids: ids.slice(at, at + CHUNK), known: out.drafts.map(({ id }) => id) });
    out.chosen.push(...part.chosen);
    out.drafts.push(...part.drafts);
    if (!at) out.languages = part.languages;
  }
  out.drafts = out.drafts.filter(({ id }) => !ids.includes(id)).slice(0, CHUNK);
  if (out.chosen.some(({ plan }) => plan) || out.drafts.some((draft) => draft.scheduled_for)) await loadZone();
  return out;
}

const WORDS: Record<Deed, { ask: string; what: string; act: (count: number) => string; did: (count: number) => string }> = {
  publish: { ask: t('pages.ManyPages.ask_publish'), what: t('pages.ManyPages.what_publish'), act: (count) => t('pages.ManyPages.do_publish', { count }), did: (count) => t('pages.ManyPages.did_publish', { count }) },
  unpublish: { ask: t('pages.ManyPages.ask_unpublish'), what: t('collections.Bulk.they_leave_the_site_at'), act: (count) => t('pages.ManyPages.do_unpublish', { count }), did: (count) => t('pages.ManyPages.did_unpublish', { count }) },
  trash: { ask: t('pages.ManyPages.ask_trash'), what: t('collections.Bulk.they_leave_the_site_at_2'), act: (count) => t('pages.ManyPages.do_trash', { count }), did: (count) => t('pages.ManyPages.did_trash', { count }) },
};

/** What the server would refuse, or what somebody should read first, waits until it is chosen. */
const goesAtFirst = ({ findings, review, unreadBy }: Chosen, held: string | undefined) =>
  !held && !review && !unreadBy && !findings.some(({ level, code }) => level === 'stop' || code === 'open_place');

/** What is about to happen to several pages, and then what did. */
export function ManyDialog({ siteId, action, ids, held = {}, close, done }: {
  siteId: string; action: Deed; ids: string[];
  /** What somebody should know first of a page, by its id. */
  held?: Record<string, string>;
  close: () => void;
  /** Something is different now. */
  done: () => void;
}) {
  const [told, tell] = useState<Told>();
  const [apart, leaveApart] = useState<Chosen[]>([]);
  const [failed, fail] = useState('');
  const [attempt, again] = useState(0);
  const [chosen, choose] = useState<ReadonlySet<string>>(new Set());
  const [also, chooseAlso] = useState<ReadonlySet<string>>(new Set());
  const [links, link] = useState(true);
  const [progress, step] = useState<number>();
  const [outcome, end] = useState<Outcome>();
  const publish = action === 'publish';
  const { ask, what, act, did } = WORDS[action];

  useEffect(() => {
    let live = true;
    fail('');
    look(siteId, ids).then((found) => {
      if (!live) return;
      const goes = (page: Chosen) => (publish ? !page.settled : action === 'trash' || page.public);
      leaveApart(found.chosen.filter((page) => !goes(page)));
      found.chosen = found.chosen.filter(goes).map((page) => {
        const said = held[page.id];
        return said ? { ...page, ready: false, findings: [{ code: 'held', level: 'warn', title: '', message: said }, ...page.findings] } : page;
      });
      tell(found);
      choose(new Set(found.chosen.filter((page) => !publish || goesAtFirst(page, held[page.id])).map(({ id }) => id)));
      chooseAlso(publish ? chosenAtFirst(found.drafts) : new Set());
    }, (cause) => live && fail(messageOf(cause)));
    return () => {
      live = false;
    };
  }, [attempt]);

  async function run() {
    const { chosen: pages, drafts, languages } = told!;
    const now = pages.filter(({ id }) => chosen.has(id));
    const out: Outcome = { done: 0, also: 0, failed: [], left: 0, unsure: 0 };
    fail('');
    step(0);
    if (publish) rememberLeft(drafts, also);
    const rest = await inParts(now.map(({ id }) => id), publish ? along(drafts, also) : [], CHUNK, {
      send: (ids, others) => {
        const part = now.filter(({ id }) => ids.includes(id));
        return post<Went>(siteId, 'bulk', {
          action, ids,
          ...(publish ? { seen: Object.fromEntries(part.map(({ id, seen }) => [id, seen])) } : { plans: Object.fromEntries(part.flatMap(({ id, plan }) => (plan ? [[id, plan.publishAt]] : []))) }),
          ...(others.length ? { with: others } : {}),
          // They go out with the first page that does.
          ...(publish && !out.done && languages === false && links ? { languages: true } : {}),
        });
      },
      heard: (went, got) => {
        out.done += went.done;
        out.also += went.with.filter(({ ok }) => ok).length;
        for (const { id, error } of [...went.with, ...went.results].filter(({ ok }) => !ok)) {
          const one = [...pages, ...drafts].find((draft) => draft.id === id);
          out.failed.push({ id, title: one?.title || t('collections.AlsoDrafts.untitled'), item: one?.kind === 'item', message: error?.message ?? t('pages.ManyPages.refused') });
        }
        step(got);
      },
    });
    Object.assign(out, { left: rest.left, unsure: rest.unsure });
    if (rest.cause && !rest.unsure) fail(messageOf(rest.cause));
    step(undefined);
    if (out.done || out.also || out.failed.length || out.unsure) {
      end(out);
      // The canvas and the lists read again what visitors see.
      if (out.done || out.also || out.unsure) globalThis.dispatchEvent(new Event('gesso:went'));
    }
  }

  const leave = () => {
    if (progress !== undefined) return;
    if (outcome) done();
    close();
  };
  const count = chosen.size;
  const pages = told?.chosen ?? [];
  const stopped = publish && worstOf([...pages, ...(told?.drafts ?? [])], new Set([...chosen, ...also])) === 'stop';
  const title = outcome ? t('pages.ManyPages.done') : ask;
  return (
    <Dialog class="many-pages" title={title} onDismiss={leave}>
      {outcome ? (
        <>
          <p role="status">{did(outcome.done)}
            {outcome.also > 0 && ' ' + t('pages.ManyPages.did_also', { count: outcome.also })}
            {outcome.failed.length > 0 && ' ' + t('pages.ManyPages.left', { count: outcome.failed.length })}
            {outcome.left > 0 && t('collections.Bulk.left_as_they_were', { left: outcome.left.toLocaleString() })}</p>
          {outcome.unsure > 0 && <Problem>{t('collections.Bulk.unsure', { count: outcome.unsure.toLocaleString() })}</Problem>}
          {outcome.failed.length > 0 && <ul class="many-left">
            {outcome.failed.map(({ id, title, item, message }) => <li key={id}><a href={item ? `?item=${encodeURIComponent(id)}` : editorHref(id)} target="_blank">{title}</a> <small>{message}</small></li>)}
          </ul>}
          {failed && <Problem>{failed}</Problem>}
          <div class="confirm-actions"><Button variant="primary" onClick={leave}>{t('pages.ManyPages.back')}</Button></div>
        </>
      ) : progress !== undefined ? (
        <>
          <p role="status">{t('pages.ManyPages.busy')}</p>
          <progress aria-label={title} value={progress} max={count} />
        </>
      ) : !told ? (
        failed ? <LoadError retry={() => again((n) => n + 1)}>{failed}</LoadError> : <Skeleton label={t('publish.bulk.loading')} />
      ) : !pages.length ? (
        <>
          <p>{publish ? t('pages.ManyPages.nothing_new') : t('pages.ManyPages.none_online')}</p>
          <div class="confirm-actions"><Button variant="primary" onClick={leave}>{t('pages.ManyPages.back')}</Button></div>
        </>
      ) : (
        <>
          <p>{what}</p>
          {publish ? <AlsoDrafts drafts={pages} chosen={chosen} choose={choose} going={[...also]} title={t('pages.ManyPages.pages')} hint={t('pages.ManyPages.each')} /> : <ul class="many-left">
            {pages.map(({ id, title, path, plan }) => <li key={id}><span>{title || t('collections.AlsoDrafts.untitled')}</span> <small>{plan ? t('pages.ManyPages.plan_ends', { when: plannedText(plan.publishAt, true) }) : path}</small></li>)}
          </ul>}
          {apart.length > 0 && <p class="many-apart">{publish ? t('pages.ManyPages.apart_settled', { names: listed(apart) }) : t('pages.ManyPages.apart_offline', { names: listed(apart) })}</p>}
          {publish && <AlsoDrafts drafts={told.drafts} chosen={also} choose={chooseAlso} going={[...chosen]} />}
          {publish && told.languages === false && <label class="check">
            <input type="checkbox" checked={links} onChange={(e) => link(e.currentTarget.checked)} />
            <span>{t('publish.languages.label')}<small>{t('publish.languages.hint')}</small></span>
          </label>}
          {stopped && <p class="many-stop" role="status">{t('pages.ManyPages.stopped')}</p>}
          {failed && <Problem>{failed}</Problem>}
          <div class="confirm-actions">
            <Button onClick={leave}>{t('collections.Bulk.cancel')}</Button>
            <Button variant={action === 'trash' ? 'danger' : 'primary'} disabled={!count} onClick={() => void run()}>{act(count + also.size)}</Button>
          </div>
        </>
      )}
    </Dialog>
  );
}

/** Ask about several pages, over whatever is on screen. */
export function openMany(about: { siteId: string; action: Deed; ids: string[]; held?: Record<string, string>; done: () => void }): void {
  const place = document.body.appendChild(document.createElement('div'));
  render(<ManyDialog {...about} close={() => {
    render(null, place);
    place.remove();
  }} />, place);
}

/** What can be done with the pages that are chosen in the list. */
export function ManyBar({ siteId, ids, stop, done }: { siteId: string; ids: string[]; stop: () => void; done: () => void }) {
  const [asking, ask] = useState<Deed>();
  const deeds: Deed[] = [...(can('publish') ? ['publish', 'unpublish'] as const : []), ...(can('delete') ? ['trash'] as const : [])];
  const [first, ...rest] = deeds;
  const names: Record<Deed, string> = { publish: t('collections.table.publish'), unpublish: t('collections.table.unpublish'), trash: t('collections.table.move_to_trash') };
  return (
    <div class="bulk-bar" role="region" aria-label={t('pages.ManyPages.chosen_pages')}>
      <strong role="status">{ids.length ? t('pages.ManyPages.chosen', { count: ids.length }) : t('pages.ManyPages.choose_some')}</strong>
      <span>
        {ids.length > 0 && first && <Button onClick={() => ask(first)}>{names[first]}</Button>}
        {ids.length > 0 && rest.length > 0 && <Menu label={t('collections.Bulk.more')} aria-label={t('pages.ManyPages.more')}>
          {rest.map((deed) => <button type="button" key={deed} class={deed === 'trash' ? 'danger' : undefined} onClick={() => ask(deed)}>{names[deed]}</button>)}
        </Menu>}
        <Close label={t('pages.ManyPages.stop')} onClick={stop} />
      </span>
      {asking && <ManyDialog key={asking} siteId={siteId} action={asking} ids={ids} close={() => ask(undefined)} done={done} />}
    </div>
  );
}
