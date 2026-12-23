import { useId } from 'preact/hooks';
import { readable } from '../ui/time';
import { Button } from '../ui/controls';
import type { NamedDraft } from './checks';
import './alsoDrafts.css';

/** What it is, and where visitors find it. */
function about({ kind, path, collection, sample, scheduled_for }: NamedDraft): string {
  const what = kind === 'template' ? 'Design of these pages'
    : kind === 'page' ? (path === '/' ? 'Front page' : `Page at ${path}`)
    : [collection, sample && 'sample text'].filter(Boolean).join(', ');
  return scheduled_for ? `${what}, planned for ${readable(Date.parse(scheduled_for))}` : what;
}

/** Drafts that can go out in the same step. Without `choose`, they are only named. */
export function AlsoDrafts({ drafts, chosen, choose, disabled }: {
  drafts: NamedDraft[];
  chosen: ReadonlySet<string>;
  choose: (next: Set<string>) => void;
  disabled?: boolean;
}) {
  const note = useId();
  if (!drafts.length) return null;
  // What visitors would miss comes first.
  const rows = [...drafts].sort((a, b) => Number(b.suggested) - Number(a.suggested));
  const some = rows.some((draft) => chosen.has(draft.id));
  return (
    <fieldset class="named-drafts" aria-describedby={note} disabled={disabled}>
      <legend>Publish these too</legend>
      <p id={note}>
        {drafts.length === 1 ? 'Visitors do not see this draft yet.' : 'Visitors do not see these drafts yet.'}
        {drafts.length > 2 && <Button variant="ghost" onClick={() => choose(new Set(some ? [] : rows.map((draft) => draft.id)))}>{some ? 'Leave all out' : 'Choose all'}</Button>}
      </p>
      <div>
        {rows.map((draft) => (
          <label key={draft.id}>
            <input type="checkbox" checked={chosen.has(draft.id)} onChange={(event) => {
              const next = new Set(chosen);
              if (event.currentTarget.checked) next.add(draft.id);
              else next.delete(draft.id);
              choose(next);
            }} />
            <span>{draft.title || 'Untitled'}<small>{about(draft)}</small></span>
          </label>
        ))}
      </div>
    </fieldset>
  );
}
