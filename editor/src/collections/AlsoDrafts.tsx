import { useId } from 'preact/hooks';
import { readable } from '../ui/time';
import { Button } from '../ui/controls';
import { openIn, type Finding, type NamedDraft } from './checks';
import './alsoDrafts.css';
import { t } from '../words';

/** What it is, and where visitors find it. */
function about({ kind, path, collection, sample, scheduled_for }: NamedDraft): string {
  const what = kind === 'template' ? t('collections.AlsoDrafts.design_of_these_pages')
    : kind === 'page' ? (path === '/' ? t('collections.AlsoDrafts.front_page') : t('collections.AlsoDrafts.page_at', { path }))
    : [collection, sample && t('collections.AlsoDrafts.sample_text')].filter(Boolean).join(', ');
  return scheduled_for ? t('collections.AlsoDrafts.planned_for', { what, parse: readable(Date.parse(scheduled_for)) }) : what;
}

/** What to look at in one of them. What is only good to know takes one quiet line. */
function Said({ id, found }: { id: string; found: Finding[] }) {
  const notes = found.filter(({ level }) => level === 'note');
  return (
    <ul id={id}>
      {found.filter((f) => !notes.includes(f)).map((f) => <li key={f.code + f.message} class={f.level}>{f.message}</li>)}
      {notes.length > 0 && <li>{notes.map((f) => f.message).join(' ')}</li>}
    </ul>
  );
}

/** Drafts that can go out in the same step. Without `choose`, they are only named. */
export function AlsoDrafts({ drafts, chosen, choose, disabled, going }: {
  drafts: NamedDraft[];
  chosen: ReadonlySet<string>;
  choose: (next: Set<string>) => void;
  disabled?: boolean;
  /** Ids of everything that goes out in any case, when the server was not told all of them at once. */
  going?: readonly string[];
}) {
  const note = useId();
  if (!drafts.length) return null;
  // What visitors would miss comes first.
  const rows = [...drafts].sort((a, b) => Number(b.suggested) - Number(a.suggested));
  const some = rows.some((draft) => chosen.has(draft.id));
  const all = new Set([...chosen, ...(going ?? [])]);
  return (
    <fieldset class="named-drafts" aria-describedby={note} disabled={disabled}>
      <legend>{t('collections.AlsoDrafts.publish_these_too')}</legend>
      <p id={note}>
        {drafts.length === 1 ? t('collections.AlsoDrafts.visitors_do_not_see_this') : t('collections.AlsoDrafts.visitors_do_not_see_these')}
        {drafts.length > 2 && <Button variant="ghost" onClick={() => choose(new Set(some ? [] : rows.map((draft) => draft.id)))}>{some ? t('collections.AlsoDrafts.leave_all_out') : t('collections.AlsoDrafts.choose_all')}</Button>}
      </p>
      <div>
        {rows.map((draft) => {
          const found = openIn(draft, all);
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
