import { useEffect, useState } from 'preact/hooks';
import { Button } from '../ui/controls';
import type { Problem, Status } from './queue';

export interface Person {
  name: string;
  you: boolean;
}

/** Something that two people changed, as each of them left it. */
export interface Side {
  what: string;
  mine: string;
  theirs: string;
}

export interface SaveView {
  /** What the messages call the document. */
  noun: string;
  status: Status;
  /** The server did not answer the last time we asked. */
  offline: boolean;
  editable: boolean;
  /** Everyone else with it open. */
  people: Person[];
  /** Something that just happened, shown for a moment instead of "Saved". */
  note: string;
  /** Batches that the server does not have yet. */
  waiting: number;
  /** Everything typed or set and not saved, for pasting somewhere safe. */
  copy: () => string;
  /** What a conflict is about. */
  sides: Side[];
  /** Other documents whose unsaved edits need a decision. */
  elsewhere: { href: string; name: string }[];
}

export interface SaveActions {
  retry(): void;
  keepMine(): void;
  useTheirs(): void;
  discard(): void;
}

const SHOWN = 4;

function Attention({ problem, view, act }: { problem: Problem<unknown>; view: SaveView; act: SaveActions }) {
  const [copied, setCopied] = useState('');
  const { reason, message, clash } = problem;
  const { sides, waiting } = view;
  const gone = clash?.overlaps.some((o) => o.gone);
  const known = !!sides.length;
  const by = clash?.by && !clash.by.you ? clash.by.name : 'Other version';
  const copy = () =>
    navigator.clipboard.writeText(view.copy()).then(
      () => setCopied('Copied'),
      () => setCopied('Couldn’t copy'),
    );
  return (
    <section class="save-panel" role="alert" aria-label="Edits not saved">
      <h2>{message}</h2>
      {clash ? (
        <>
          <p>
            {known
              ? 'You both edited the same thing, so nothing was overwritten.'
              : 'Your edits are older than the changes Gesso can compare them with, so nothing was overwritten.'}
          </p>
          <ul>
            {sides.slice(0, SHOWN).map(({ what, mine, theirs }, i) => (
              <li key={i}>
                <b>{what}</b>
                <dl>
                  <dt>Yours</dt>
                  <dd>{mine}</dd>
                  <dt>{by}</dt>
                  <dd>{theirs}</dd>
                </dl>
              </li>
            ))}
          </ul>
          {sides.length > SHOWN && <p>And {sides.length - SHOWN} more.</p>}
        </>
      ) : (
        waiting > 0 && (
          <p>
            {reason === 'rejected'
              ? 'This edit is kept on this device until you change or discard it. The others are saved.'
              : 'Your edits are kept on this device until you decide.'}
          </p>
        )
      )}
      <div class="save-actions">
        {reason === 'signin' && (
          <a class="g-button g-button--primary" href="/editor/" target="_blank" rel="noopener">
            Sign in
          </a>
        )}
        {clash && !gone && (
          <Button variant="primary" onClick={act.keepMine}>
            Keep mine
          </Button>
        )}
        {clash && <Button onClick={act.useTheirs}>{gone || !known ? 'Discard mine' : 'Use theirs'}</Button>}
        {!clash && <Button onClick={act.retry}>Retry</Button>}
        {!clash && reason !== 'signin' && (
          <Button variant="danger" onClick={act.discard}>
            {reason === 'rejected' ? 'Discard this edit' : 'Discard my edits'}
          </Button>
        )}
        {waiting > 0 && (
          <Button variant="ghost" onClick={copy}>
            {copied || 'Copy mine'}
          </Button>
        )}
      </div>
    </section>
  );
}

function label({ status, offline, note, noun }: SaveView): string {
  switch (status.kind) {
    case 'saving':
      return 'Saving…';
    case 'waiting':
      return status.offline ? 'Offline, will retry' : 'Not saved, will retry';
    case 'stopped':
      return 'Needs attention';
    case 'loading':
      return offline ? 'Offline' : `Loading the saved ${noun}…`;
    default:
      return offline ? 'Offline' : note || 'Saved';
  }
}

export function SaveStatus({ view, act }: { view: SaveView; act: SaveActions }) {
  const { status, people, elsewhere } = view;
  const problem = status.kind === 'stopped' ? status.problem : null;
  const [open, setOpen] = useState(true);
  // A new problem opens the panel even if the last one was tucked away.
  useEffect(() => setOpen(true), [problem]);
  const state = status.kind === 'saved' && view.offline ? 'waiting' : status.kind;
  const text = label(view);
  const names = people.map((p) => (p.you ? 'You, in another tab' : p.name));
  return (
    <>
      {(view.editable || state !== 'saved' || view.note) &&
        (problem || status.kind === 'waiting' ? (
          <button
            type="button"
            class="save-state"
            data-state={state}
            aria-expanded={problem ? open : undefined}
            title={problem ? problem.message : 'Your edits are kept on this device. Select to try again now.'}
            onClick={() => (problem ? setOpen(!open) : act.retry())}
          >
            {text}
          </button>
        ) : (
          <span class="save-state" data-state={state}>
            {text}
          </span>
        ))}
      <span class="sr-only" role="status">
        {state === 'saving' || state === 'loading' ? '' : text}
      </span>
      {names.length > 0 && (
        <span class="people" role="img" aria-label={`Also here: ${names.join(', ')}`} title={`Also here: ${names.join(', ')}`}>
          {people.slice(0, 3).map((p, i) => (
            <i key={i} aria-hidden="true">
              {p.you ? '↔' : Array.from(p.name)[0]?.toUpperCase()}
            </i>
          ))}
          {people.length > 3 && <i aria-hidden="true">+{people.length - 3}</i>}
        </span>
      )}
      {problem && open && <Attention key={problem.message} problem={problem} view={view} act={act} />}
      {!problem && elsewhere.length > 0 && (
        <section class="save-panel" role="alert" aria-label="Edits not saved">
          <h2>Edits on another {view.noun} aren’t saved</h2>
          <ul>
            {elsewhere.map((p) => (
              <li key={p.href}>
                <a href={p.href}>{p.name || `Untitled ${view.noun}`}</a>
              </li>
            ))}
          </ul>
        </section>
      )}
    </>
  );
}
