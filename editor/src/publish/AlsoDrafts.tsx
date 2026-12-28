import { useId } from 'preact/hooks';
import { plannedText } from './siteZone';
import { Button } from '../ui/controls';
import { openIn, type Finding, type NamedDraft } from './checks';
import './alsoDrafts.css';
import { t } from '../words';

/** What it is, and where visitors find it. */
function about({ kind, path, collection, sample, scheduled_for, unreadBy, waiting = [], review, release, public: older }: NamedDraft): string {
  const what = kind === 'template' ? t('collections.AlsoDrafts.design_of_these_pages')
    : kind === 'part' ? t('publish.too.part')
    : kind === 'page' ? (path === '/' ? t('collections.AlsoDrafts.front_page') : t('collections.AlsoDrafts.page_at', { path }))
    : [collection, sample && t('collections.AlsoDrafts.sample_text')].filter(Boolean).join(', ');
  const others = waiting.filter(({ agent }) => !agent || !unreadBy).map(({ name }) => name ?? t('publish.others.former'));
  return [what, older && t('publish.too.older'), others.length > 0 && t('publish.too.others', { who: others.join(', ') }), review && t('publish.too.review'), release && t('publish.too.release', { name: release.name }), !release && scheduled_for && t('collections.AlsoDrafts.planned_for_2', { scheduled_for: plannedText(scheduled_for) }), unreadBy && t('publish.too.unread', { agent: unreadBy })].filter(Boolean).join(', ');
}

/** What to look at in one of them. What is only good to know waits until somebody opens it. */
function Said({ id, found }: { id: string; found: Finding[] }) {
  return <ul id={id}>{found.map((f) => <li key={f.code + f.message} class={f.level}>{f.message}</li>)}</ul>;
}

/** Drafts that can go out in the same step. Without `choose`, they are only named. */
export function AlsoDrafts({ drafts, chosen, choose, disabled, going, title, hint }: {
  drafts: NamedDraft[];
  chosen: ReadonlySet<string>;
  choose: (next: Set<string>) => void;
  disabled?: boolean;
  /** Ids of everything that goes out in any case, when the server was not told all of them at once. */
  going?: readonly string[];
  /** What the list is, when somebody chose these and not something else. They hear of every one what there is to look at. */
  title?: string;
  hint?: string;
}) {
  const note = useId();
  if (!drafts.length) return null;
  // What visitors would miss comes first.
  const rows = [...drafts].sort((a, b) => Number(b.suggested) - Number(a.suggested));
  const some = rows.some((draft) => chosen.has(draft.id));
  const all = new Set([...chosen, ...(going ?? [])]);
  return (
    <fieldset class="named-drafts" aria-describedby={note} disabled={disabled}>
      <legend>{title ?? t('publish.too.title')}</legend>
      <p id={note}>
        {hint ?? (drafts.length === 1 ? t('collections.AlsoDrafts.visitors_do_not_see_this') : t('collections.AlsoDrafts.visitors_do_not_see_these'))}
        {drafts.length > 2 && <Button variant="ghost" onClick={() => choose(new Set(some ? [] : rows.map((draft) => draft.id)))}>{some ? t('collections.AlsoDrafts.leave_all_out') : t('collections.AlsoDrafts.choose_all')}</Button>}
      </p>
      <div>
        {rows.map((draft) => {
          const found = openIn(draft, title ? new Set([...all, draft.id]) : all).filter(({ level }) => level !== 'note');
          const said = found.length ? `${note}-${draft.id}` : undefined;
          return (
            <div key={draft.id}>
              <label>
                <input type="checkbox" checked={chosen.has(draft.id)} aria-describedby={said} onChange={(event) => {
                  const next = new Set(chosen);
                  if (event.currentTarget.checked) next.add(draft.id);
                  else next.delete(draft.id);
                  choose(next);
                }} />
                <span>{draft.title || t('collections.AlsoDrafts.untitled')}<small>{about(draft)}</small></span>
              </label>
              {said && <Said id={said} found={found} />}
            </div>
          );
        })}
      </div>
    </fieldset>
  );
}
