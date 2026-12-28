import { useEffect, useState } from 'preact/hooks';
import { Button } from '../ui/controls';
import type { Problem, Status } from './queue';
import { writingHere } from './whereabouts';
import { t } from '../words';

export interface Person {
  name: string;
  you: boolean;
  /** Where this person writes: a block, or a field with the number of a paragraph. */
  place?: string;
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
  /** Head office keeps it the same at all locations. */
  fixed?: boolean;
  /** Everyone else with it open. */
  people: Person[];
  /** Names of those who write in the very thing that is selected here. */
  here?: string[];
  /** Something that just happened, shown for a moment instead of "Saved". */
  note: string;
  /** Batches that the server does not have yet. */
  waiting: number;
  /** Everything typed or set and not saved, for pasting somewhere safe. */
  copy: () => string;
  /** What a conflict is about. */
  sides: Side[];
  /** Who kept their own words instead of those of this person. */
  lostTo?: string;
  /** Other documents whose unsaved edits need a decision. */
  elsewhere: { href: string; name: string }[];
}

export interface SaveActions {
  retry(): void;
  keepMine(): void;
  useTheirs(): void;
  discard(): void;
  /** Put back what somebody else did not choose, or leave it as it is. */
  bringBack?(): void;
  letGo?(): void;
}

const SHOWN = 4;

/** Somebody decided against the words of this person, who would not notice otherwise. */
function NotKept({ by, act }: { by: string; act: SaveActions }) {
  return (
    <section class="save-panel is-note" role="alert">
      <h2>{t('api.SaveStatus.kept_theirs', { name: by })}</h2>
      <p>{t('api.SaveStatus.yours_is_in_history')}</p>
      <div class="save-actions">
        <Button variant="primary" onClick={act.bringBack}>{t('api.SaveStatus.bring_mine_back')}</Button>
        <Button onClick={act.letGo}>{t('api.SaveStatus.use_theirs')}</Button>
      </div>
    </section>
  );
}

function Attention({ problem, view, act }: { problem: Problem<unknown>; view: SaveView; act: SaveActions }) {
  const [copied, setCopied] = useState('');
  const { reason, message, clash } = problem;
  const { sides, waiting } = view;
  const gone = clash?.overlaps.some((o) => o.gone);
  const known = !!sides.length;
  const by = clash?.by && !clash.by.you ? clash.by.name : t('api.SaveStatus.other_version');
  const copy = () =>
    navigator.clipboard.writeText(view.copy()).then(
      () => setCopied(t('api.SaveStatus.copied')),
      () => setCopied(t('api.SaveStatus.couldnt_copy')),
    );
  return (
    <section class="save-panel" role="alert" aria-label={t('api.SaveStatus.edits_not_saved')}>
      <h2>{message}</h2>
      {clash ? (
        <>
          <p>
            {known
              ? t('api.SaveStatus.you_both_edited_the_same')
              : t('api.SaveStatus.your_edits_are_older_than')}
          </p>
          <ul>
            {sides.slice(0, SHOWN).map(({ what, mine, theirs }, i) => (
              <li key={i}>
                <b>{what}</b>
                <dl>
                  <dt>{t('api.SaveStatus.yours')}</dt>
                  <dd>{mine}</dd>
                  <dt>{by}</dt>
                  <dd>{theirs}</dd>
                </dl>
              </li>
            ))}
          </ul>
          {sides.length > SHOWN && <p>{t('api.SaveStatus.and_more', { value: sides.length - SHOWN })}</p>}
          {!gone && <p>{t('api.SaveStatus.other_stays_in_history')}</p>}
        </>
      ) : (
        waiting > 0 && (
          <p>
            {reason === 'rejected'
              ? t('api.SaveStatus.this_edit_is_kept_on')
              : t('api.SaveStatus.your_edits_are_kept_on')}
          </p>
        )
      )}
      <div class="save-actions">
        {reason === 'signin' && (
          <a class="g-button g-button--primary" href="/editor/" target="_blank" rel="noopener">
            {problem.over ? t('api.SaveStatus.open_the_demo') : t('api.SaveStatus.sign_in')}
          </a>
        )}
        {clash && !gone && (
          <Button variant="primary" onClick={act.keepMine}>
            {t('api.SaveStatus.keep_mine')}
          </Button>
        )}
        {clash && <Button onClick={act.useTheirs}>{gone || !known ? t('api.SaveStatus.discard_mine') : t('api.SaveStatus.use_theirs')}</Button>}
        {!clash && <Button onClick={act.retry}>{t('api.SaveStatus.retry')}</Button>}
        {!clash && reason !== 'signin' && reason !== 'full' && (
          <Button variant="danger" onClick={act.discard}>
            {reason === 'rejected' ? t('api.SaveStatus.discard_this_edit') : t('api.SaveStatus.discard_my_edits')}
          </Button>
        )}
        {waiting > 0 && (
          <Button variant="ghost" onClick={copy}>
            {copied || t('api.SaveStatus.copy_mine')}
          </Button>
        )}
      </div>
    </section>
  );
}

function label({ status, offline, note, noun }: SaveView): string {
  switch (status.kind) {
    case 'saving':
      return t('api.SaveStatus.saving');
    case 'waiting':
      return status.offline ? t('api.SaveStatus.offline_will_retry') : t('api.SaveStatus.not_saved_will_retry');
    case 'stopped':
      return t('api.SaveStatus.needs_attention');
    case 'loading':
      return offline ? t('api.SaveStatus.offline') : t('api.SaveStatus.loading_the_saved', { noun });
    default:
      return offline ? t('api.SaveStatus.offline') : note || t('api.SaveStatus.saved');
  }
}

export function SaveStatus({ view, act }: { view: SaveView; act: SaveActions }) {
  const { status, people, elsewhere } = view;
  const stopped = status.kind === 'stopped' ? status.problem : null;
  const why = status.kind === 'waiting' ? status.why : undefined;
  const problem: Problem<unknown> | null = why ? { reason: 'full', message: why } : stopped;
  const [open, setOpen] = useState(true);
  // A new problem opens the panel even if the last one was tucked away.
  useEffect(() => setOpen(true), [stopped, why]);
  const state = status.kind === 'saved' && view.offline ? 'waiting' : status.kind;
  const text = label(view);
  const names = people.map((p) => p.name);
  return (
    <>
      {(view.editable || state !== 'saved' || view.note) &&
        (problem || status.kind === 'waiting' ? (
          <button
            type="button"
            class="save-state"
            data-state={state}
            aria-expanded={problem ? open : undefined}
            title={problem ? problem.message : t('api.SaveStatus.your_edits_are_kept_on_2')}
            onClick={() => (problem ? setOpen(!open) : act.retry())}
          >
            {text}
          </button>
        ) : (
          <span class="save-state" data-state={state}>
            {text}
          </span>
        ))}
      {view.fixed && <a class="save-state" href="?tab=Head%20office">{t('api.SaveStatus.fixed_by_head_office')}</a>}
      <span class="sr-only" role="status">
        {state === 'saving' || state === 'loading' ? '' : text}
      </span>
      {names.length > 0 && (
        <span class="people" role="img" aria-label={t('api.SaveStatus.also_here', { names: names.join(', ') })} title={t('api.SaveStatus.also_here', { names: names.join(', ') })}>
          {people.slice(0, 3).map((p, i) => (
            <i key={i} aria-hidden="true">
              {Array.from(p.name)[0]?.toUpperCase()}
            </i>
          ))}
          {people.length > 3 && <i aria-hidden="true">+{people.length - 3}</i>}
        </span>
      )}
      {!!view.here?.length && !(problem && open) && <span class="people-here" role="status">{writingHere(view.here)}</span>}
      {problem && open && <Attention key={problem.message} problem={problem} view={view} act={act} />}
      {!problem && view.lostTo && <NotKept by={view.lostTo} act={act} />}
      {!problem && !view.lostTo && elsewhere.length > 0 && (
        <section class="save-panel" role="alert" aria-label={t('api.SaveStatus.edits_not_saved')}>
          <h2>{t('api.SaveStatus.edits_on_another_arent_saved', { noun: view.noun })}</h2>
          <ul>
            {elsewhere.map((p) => (
              <li key={p.href}>
                <a href={p.href}>{p.name || t('api.SaveStatus.untitled', { noun: view.noun })}</a>
              </li>
            ))}
          </ul>
        </section>
      )}
    </>
  );
}
