import { useEffect, useState } from 'preact/hooks';
import { kindLabel } from '../canvas/kinds';
import { findNode } from '../state/find';
import type { Binding, Node, Op } from '../state/types';
import { Button } from '../ui/controls';
import { fieldOf, nodeOf, type Item, type Overlap, type Problem, type Status } from './persist';

export interface Person {
  name: string;
  you: boolean;
}

export interface SaveView {
  status: Status;
  /** The server did not answer the last time we asked. */
  offline: boolean;
  editable: boolean;
  /** Everyone else with this page open. */
  people: Person[];
  /** Something that just happened, shown for a moment instead of "Saved". */
  note: string;
  waiting: readonly Item[];
  /** Other pages whose unsaved edits need a decision. */
  elsewhere: { page: string; name: string }[];
}

export interface SaveActions {
  retry(): void;
  keepMine(): void;
  useTheirs(): void;
  discard(): void;
}

const plain = (text: string) =>
  text
    .replace(/<br\s*\/?>/g, '\n')
    .replace(/<[^>]+>/g, '')
    .trim();

function textOf(node: Node): string {
  const { text, label } = node.props as { text?: unknown; label?: unknown };
  const own = [text, label].find((v): v is string => typeof v === 'string' && !!v) ?? '';
  return [plain(own), ...node.children.map(textOf)].filter(Boolean).join('\n');
}

const source = (binding: Binding | null | undefined) => {
  if (!binding) return 'None';
  const { collection, field, href, props = {}, list = {} } = binding;
  // As in "sort: published desc" or "limit: 3".
  const settings = Object.entries(list).map(([name, v]) => `${name.replace('_', ' ')}: ${Array.isArray(v) ? v.map((x) => Object.values(x).join(' ')).join(', ') : v}`);
  return [collection, field, href, ...Object.values(props), ...settings].filter(Boolean).join(' / ');
};

function valueOf(op: Op): string {
  switch (op.op) {
    case 'insert':
      return textOf(op.node) || `New ${kindLabel(op.node.kind)}`;
    case 'remove':
      return 'Removed';
    case 'move':
      return 'Moved';
    case 'set':
    case 'set_style':
      return plain(String(op.value));
    case 'set_content':
      return plain(op.content ?? '');
    case 'set_binding':
      return source(op.binding);
    default:
      return 'Cleared';
  }
}

function theirValue(node: Node, field: string): string {
  if (field === 'block') return 'Moved or changed';
  if (field === 'text') return plain(textOf({ ...node, children: [] } as Node));
  if (field === 'binding') return source(node.binding);
  const style = field.startsWith('style.');
  const from: object = style ? (node.style ?? {}) : node.props;
  return String(Reflect.get(from, style ? field.slice(6) : field) ?? '') || 'None';
}

/** `style.mobile:font-size` reads as "font size (mobile)". */
export function fieldLabel(field: string): string {
  if (field === 'block') return 'position';
  if (field === 'binding') return 'collection';
  const [, device, name] = /^(?:style\.)?(?:(tablet|mobile):)?(.*)$/.exec(field)!;
  return name.replaceAll('-', ' ') + (device ? ` (${device})` : '');
}

/** What the two edits have in common, as in "Paragraph text" or "Heading font size (mobile)". */
export function overlapLabel(kind: string, field: string): string {
  const name = `${kind === 'text' ? 'paragraph' : kindLabel(kind)} ${fieldLabel(field)}`;
  return name[0].toUpperCase() + name.slice(1);
}

/** Everything typed or set and not saved, for pasting somewhere safe. */
export function copyText(waiting: readonly Item[]): string {
  const last = new Map<string, string>();
  for (const op of waiting.flatMap((item) => item.patch)) {
    const field = fieldOf(op);
    if (op.op === 'set' && op.prop === 'rich') continue;
    const value = valueOf(op);
    last.set(`${nodeOf(op)} ${field}`, field === 'text' || field === 'block' ? value : `${fieldLabel(field)}: ${value}`);
  }
  return [...last.values()].join('\n\n');
}

function Difference({ overlap, waiting, root, by }: { overlap: Overlap; waiting: readonly Item[]; root: Node; by: string }) {
  const mine = waiting
    .flatMap((item) => item.patch)
    .filter((op) => nodeOf(op) === overlap.node && fieldOf(op) === overlap.field && !(op.op === 'set' && op.prop === 'rich'))
    .at(-1);
  const node = findNode(root, overlap.node);
  return (
    <li>
      <b>{node ? overlapLabel(node.kind, overlap.field) : 'Deleted block'}</b>
      <dl>
        <dt>Yours</dt>
        <dd>{mine ? valueOf(mine) || 'Empty' : 'Changed'}</dd>
        <dt>{by}</dt>
        <dd>{node ? theirValue(node, overlap.field) || 'Empty' : 'Deleted'}</dd>
      </dl>
    </li>
  );
}

const SHOWN = 4;

function Attention({ problem, view, act }: { problem: Problem; view: SaveView; act: SaveActions }) {
  const [copied, setCopied] = useState('');
  const { reason, message, clash } = problem;
  const { waiting } = view;
  const gone = clash?.overlaps.some((o) => o.gone);
  const known = !!clash?.overlaps.length;
  const by = clash?.by && !clash.by.you ? clash.by.name : 'Other version';
  const copy = () =>
    navigator.clipboard.writeText(copyText(waiting)).then(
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
            {clash.overlaps.slice(0, SHOWN).map((o) => (
              <Difference key={o.node + o.field} overlap={o} waiting={waiting} root={clash.page.root} by={by} />
            ))}
          </ul>
          {clash.overlaps.length > SHOWN && <p>And {clash.overlaps.length - SHOWN} more.</p>}
        </>
      ) : (
        waiting.length > 0 && <p>Your edits are kept on this device until you decide.</p>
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
        {waiting.length > 0 && (
          <Button variant="ghost" onClick={copy}>
            {copied || 'Copy mine'}
          </Button>
        )}
      </div>
    </section>
  );
}

function label({ status, offline, note }: SaveView): string {
  switch (status.kind) {
    case 'saving':
      return 'Saving…';
    case 'waiting':
      return status.offline ? 'Offline, will retry' : 'Not saved, will retry';
    case 'stopped':
      return 'Needs attention';
    case 'loading':
      return offline ? 'Offline' : 'Loading the saved page…';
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
          <h2>Edits on another page aren’t saved</h2>
          <ul>
            {elsewhere.map((p) => (
              <li key={p.page}>
                <a href={'?page=' + encodeURIComponent(p.page)}>{p.name || 'Untitled page'}</a>
              </li>
            ))}
          </ul>
        </section>
      )}
    </>
  );
}
