import { render } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';
import { Button, Dialog, Input, Select } from '../ui/controls';
import { fieldProblem, useFieldErrors } from '../ui/fieldErrors';
import { Skeleton } from '../ui/kit';
import { LoadError, useLoaded } from '../ui/loaded';
import { SHOWN_ONCE, useUnsavedInside, useUnsaved } from '../ui/unsaved';
import { makeLink, readLinks, type Addresses, type Draft, type PreviewLink } from './api';
import { Given } from './Given';
import { WORDS } from './words';
import './share.css';

/** Over whatever is on screen, so that pages and items open it the same way. */
export function openShare(draft: Draft): void {
  const place = document.body.appendChild(document.createElement('div'));
  const close = () => {
    render(null, place);
    place.remove();
  };
  render(<ShareDialog draft={draft} close={close} />, place);
}

export function ShareDialog({ draft, close }: { draft: Draft; close: () => void }) {
  const given = useLoaded((signal) => readLinks(draft, signal), [draft.kind, draft.id]);
  const [ready, setReady] = useState<{ id: string } & Addresses>();
  const [busy, setBusy] = useState(false);
  const { mayClose } = useUnsavedInside();
  const { value } = given;
  const nothing = value && !value.hasPage && !value.maySite;

  function made({ url, front, ...link }: PreviewLink & Addresses) {
    if (value) given.set({ ...value, links: [link, ...value.links] });
    else given.reload();
    setReady({ id: link.id, url, front });
  }
  return (
    <Dialog title={WORDS.title} class="share-dialog" onDismiss={() => !busy && mayClose() && close()}>
      {value?.demo && <p><strong>{value.demo}</strong></p>}
      {ready ? <Ready {...ready} />
        : nothing ? <p>{WORDS.noPage(draft.noun)}</p>
          : <NewLink draft={draft} hasPage={value?.hasPage ?? true} maySite={value?.maySite ?? false}
              busy={busy} off={!!value?.demo} setBusy={setBusy} made={made} />}
      <section class="share-given" aria-labelledby="share-given">
        <h3 id="share-given">{WORDS.given}</h3>
        {given.error ? <LoadError retry={given.reload}>{WORDS.notLoaded}</LoadError> : !value && <Skeleton label={WORDS.loading} />}
        {value && <Given links={value.links} name={(link) => WORDS.scope(link, draft.noun)} fresh={ready?.id}
          gone={(id) => given.set({ ...value, links: value.links.filter((link) => link.id !== id) })} />}
      </section>
    </Dialog>
  );
}

function NewLink({ draft, hasPage, maySite, busy: making, off, setBusy, made }: {
  draft: Draft; hasPage: boolean; maySite: boolean; busy: boolean; off: boolean; setBusy: (busy: boolean) => void;
  made: (link: PreviewLink & Addresses) => void;
}) {
  const [wanted, want] = useState(false);
  const whole = maySite && (wanted || !hasPage);
  const [days, setDays] = useState(7);
  const [password, setPassword] = useState('');
  const [comments, setComments] = useState(false);
  const [note, setNote] = useState('');
  const errors = useFieldErrors();
  const busy = making || off;
  useUnsaved(!!password || !!note.trim());

  async function submit(event: Event) {
    event.preventDefault();
    if (busy) return;
    setBusy(true);
    errors.clear();
    try {
      // The link shows what the server has.
      await draft.save().catch(() => {
        throw fieldProblem('', WORDS.notSaved);
      });
      made(await makeLink(draft, whole, {
        days, comments, ...(password && { password }), ...(note.trim() && { note: note.trim() }),
      }));
    } catch (cause) {
      errors.fail(cause);
    } finally {
      setBusy(false);
    }
  }
  return (
    <form class="share-new" onSubmit={submit}>
      {hasPage ? <p>{WORDS.intro(draft.noun)}</p> : <p>{WORDS.noPage(draft.noun)} {WORDS.noPageWhole}</p>}
      {maySite && hasPage && (
        <fieldset disabled={busy}>
          <legend>{WORDS.what}</legend>
          <label class="share-choice">
            <input type="radio" name="share-what" checked={!whole} onChange={() => want(false)} />
            <span>{WORDS.one(draft.noun)}<small>{WORDS.oneHint}</small></span>
          </label>
          <label class="share-choice">
            <input type="radio" name="share-what" checked={whole} onChange={() => want(true)} />
            <span>{WORDS.whole}<small>{WORDS.wholeHint}</small></span>
          </label>
        </fieldset>
      )}
      <div class="share-pair">
        <label>
          {WORDS.time}
          <Select value={String(days)} disabled={busy} onChange={(e) => setDays(Number(e.currentTarget.value))} {...errors.at('days')}>
            {WORDS.days.map(([value, label]) => <option key={value} value={value}>{label}</option>)}
          </Select>
          {errors.note('days')}
        </label>
        <label>
          {WORDS.password}
          {/* Shown while it is typed: it is made up here, to be told to somebody else. */}
          <Input type="text" autoComplete="off" spellcheck={false} value={password} maxLength={200} disabled={busy}
            onInput={(e) => setPassword(e.currentTarget.value)} {...errors.at('password', 'share-password')} />
          {errors.note('password')}
          <small id="share-password">{WORDS.passwordHint}</small>
        </label>
      </div>
      <label class="share-line">
        {WORDS.note}
        <Input value={note} maxLength={80} disabled={busy} autoComplete="off"
          onInput={(e) => setNote(e.currentTarget.value)} {...errors.at('note', 'share-note')} />
        {errors.note('note')}
        <small id="share-note">{WORDS.noteHint}</small>
      </label>
      <label class="share-choice">
        <input type="checkbox" checked={comments} disabled={busy} onChange={(e) => setComments(e.currentTarget.checked)} />
        <span>{WORDS.comments}</span>
      </label>
      <div class="share-actions">
        {errors.rest()}
        <Button variant="primary" type="submit" aria-disabled={busy || undefined}>{making ? WORDS.making : WORDS.make}</Button>
      </div>
    </form>
  );
}

/** The address, for the only time that it is known. */
function Ready({ url, front }: Addresses) {
  const [copied, setCopied] = useState(false);
  useUnsaved(!copied, SHOWN_ONCE);
  const both = !!url && !!front;
  return (
    <section class="share-ready" aria-labelledby="share-ready">
      <h3 id="share-ready">{WORDS.ready}</h3>
      <p>{WORDS.readyHint}</p>
      {front && <Address label={WORDS.front} shown url={front} first copied={() => setCopied(true)} />}
      {url && <Address label={both ? WORDS.here : WORDS.address} shown={both} url={url} first={!front} copied={() => setCopied(true)} />}
    </section>
  );
}

function Address({ label, shown, url, first, copied }: { label: string; shown: boolean; url: string; first: boolean; copied: () => void }) {
  const field = useRef<HTMLInputElement>(null);
  const [note, setNote] = useState('');
  useEffect(() => { if (first) field.current?.select(); }, []);
  async function copy() {
    try {
      await navigator.clipboard.writeText(url);
      copied();
      setNote(WORDS.copied);
    } catch {
      field.current?.select();
      setNote(WORDS.copyFailed);
    }
  }
  return (
    <div class="share-address">
      {shown && <strong aria-hidden="true">{label}</strong>}
      <Input ref={field} readOnly aria-label={label} value={url}
        onFocus={(e) => e.currentTarget.select()} onCopy={copied} />
      <div class="share-actions">
        <span role="status">{note}</span>
        <a class="g-button g-button--secondary" href={url} target="_blank" rel="noopener noreferrer">{WORDS.look}</a>
        <Button variant={first ? 'primary' : undefined} onClick={() => void copy()}>{WORDS.copy}</Button>
      </div>
    </div>
  );
}
