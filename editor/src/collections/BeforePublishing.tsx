import { useId, useState } from 'preact/hooks';
import { can } from '../state/role';
import { Button, Dialog } from '../ui/controls';
import type { Checks, Finding } from './checks';

/** Said by the list of drafts, in better words. */
const LISTED = ['reference_draft', 'template_draft'];

export const chosenAtFirst = (checks: Checks | undefined | null) => new Set(checks?.drafts.map((draft) => draft.id));

function List({ rows, reveal }: { rows: Finding[]; reveal?: (field: string) => void }) {
  return (
    <ul>
      {rows.map((f) => (
        <li key={f.code + f.message}>
          <strong>{f.title}</strong> {f.message}
          {reveal && f.fields?.[0] && <> <Button variant="ghost" onClick={() => reveal(f.fields![0])}>Go there</Button></>}
          {f.code === 'site_links' && can('manageAppearance') && <> <a href="?tab=Navigation">Open Navigation</a></>}
        </li>
      ))}
    </ul>
  );
}

/** What a visitor would notice on the finished page, and the drafts that can go out with it. */
export function Look({ id, checks, chosen, choose, reveal, blocking = true }: {
  id: string;
  checks: Checks;
  chosen: ReadonlySet<string>;
  /** Without it, the drafts are only named. */
  choose?: (next: Set<string>) => void;
  reveal?: (field: string) => void;
  /** Whether to say what keeps it from being published. */
  blocking?: boolean;
}) {
  const heading = useId();
  const { drafts, findings } = checks;
  const listed = drafts.length > 0 && choose;
  const stops = blocking ? findings.filter((f) => f.level === 'stop') : [];
  const rows = findings.filter((f) => f.level !== 'stop' && !(listed && LISTED.includes(f.code)));
  const serious = rows.filter((f) => f.level === 'warn');
  const minor = rows.filter((f) => f.level === 'note');
  return (
    <>
      {stops.length > 0 && (
        <section class="item-problems">
          <h3>This keeps it from being published</h3>
          <List rows={stops} reveal={reveal} />
        </section>
      )}
      {listed && (
        <fieldset class="named-drafts" aria-describedby={heading}>
          <legend>Publish these too</legend>
          <p id={heading}>{drafts.length === 1 ? 'This is still a draft. Visitors do not see it yet.' : 'These are still drafts. Visitors do not see them yet.'}</p>
          <div>
            {drafts.map((draft) => (
              <label key={draft.id}>
                <input type="checkbox" checked={chosen.has(draft.id)} onChange={(event) => {
                  const next = new Set(chosen);
                  if (event.currentTarget.checked) next.add(draft.id);
                  else next.delete(draft.id);
                  choose(next);
                }} />
                <span>{draft.title}</span>
              </label>
            ))}
          </div>
        </fieldset>
      )}
      {serious.length + minor.length > 0 ? (
        <section class="item-findings">
          <h3>{serious.length ? 'Worth a look' : 'Good to know'}</h3>
          <List rows={[...serious, ...minor]} reveal={reveal} />
        </section>
      ) : !stops.length && !listed && <section class="item-findings"><h3>Nothing to fix on the finished page</h3></section>}
      {checks.path && (
        <p class="see-finished"><a href={`/api/editor/items/${encodeURIComponent(id)}/preview`} target="_blank" rel="noopener">See the finished page</a></p>
      )}
    </>
  );
}

/** Between the Publish button and the site, only when there is something to say. */
export function BeforePublishing({ id, one, checks, live, busy, publish, reveal, close }: {
  id: string;
  one: string;
  checks: Checks;
  live: boolean;
  busy: boolean;
  publish: (also: string[]) => void;
  reveal: (field: string) => void;
  close: () => void;
}) {
  const [chosen, choose] = useState<Set<string>>(() => chosenAtFirst(checks));
  const stopped = checks.findings.some((f) => f.level === 'stop');
  const go = live ? 'Publish changes' : 'Publish';
  return (
    <Dialog title={live ? `Publish the changes to this ${one}?` : `Publish this ${one}?`} class="item-review" onDismiss={() => !busy && close()}>
      <Look id={id} checks={checks} chosen={chosen} choose={choose} reveal={(field) => {
        close();
        // The dialog gives the cursor back first.
        requestAnimationFrame(() => reveal(field));
      }} />
      <div class="confirm-actions">
        <Button disabled={busy} onClick={close}>Keep editing</Button>
        <Button variant="primary" disabled={busy || stopped} onClick={() => publish([...chosen])}>
          {busy ? 'Publishing…' : chosen.size ? `Publish all ${chosen.size + 1}` : go}
        </Button>
      </div>
    </Dialog>
  );
}
