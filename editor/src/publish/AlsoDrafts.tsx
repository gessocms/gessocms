import { useId } from 'preact/hooks';
import { plannedText } from './siteZone';
import { Button } from '../ui/controls';
import { openIn, type Finding, type NamedDraft } from './checks';
import { publish } from '../words/publish';
import './alsoDrafts.css';

/** What it is, and where visitors find it. */
function about({ kind, path, collection, sample, scheduled_for, unreadBy }: NamedDraft): string {
  const what = kind === 'template' ? 'Design of these pages'
    : kind === 'page' ? (path === '/' ? 'Front page' : `Page at ${path}`)
    : [collection, sample && 'sample text'].filter(Boolean).join(', ');
  return [what, scheduled_for && `planned for ${plannedText(scheduled_for)}`, unreadBy && publish.too.unread(unreadBy)].filter(Boolean).join(', ');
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
      <legend>{publish.too.title}</legend>
      <p id={note}>
        {drafts.length === 1 ? 'Visitors do not see this draft yet.' : 'Visitors do not see these drafts yet.'}
        {drafts.length > 2 && <Button variant="ghost" onClick={() => choose(new Set(some ? [] : rows.map((draft) => draft.id)))}>{some ? 'Leave all out' : 'Choose all'}</Button>}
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
                <span>{draft.title || 'Untitled'}<small>{about(draft)}</small></span>
              </label>
              {said && <Said id={said} found={found} />}
            </div>
          );
        })}
      </div>
    </fieldset>
  );
}
