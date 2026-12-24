import { render } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';
import { messageOf } from '../api/request';
import { Button, Dialog, Input, Select } from '../ui/controls';
import { fieldProblem, useFieldErrors } from '../ui/fieldErrors';
import { LoadError, useLoaded } from '../ui/loaded';
import { SHOWN_ONCE, useUnsavedInside, useUnsaved } from '../ui/unsaved';
import { makeLink, readLinks, withdrawLink, type Draft, type PreviewLink } from './api';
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
  const [url, setUrl] = useState('');
  const [busy, setBusy] = useState(false);
  const { mayClose } = useUnsavedInside();
  const { value } = given;
  const nothing = value && !value.hasPage && !value.maySite;

  function made({ url, ...link }: PreviewLink & { url: string }) {
    if (value) given.set({ ...value, links: [link, ...value.links] });
    else given.reload();
    setUrl(url);
  }
  return (
    <Dialog title={WORDS.title} class="share-dialog" onDismiss={() => !busy && mayClose() && close()}>
      {url ? <Ready url={url} />
        : nothing ? <p>{WORDS.noPage(draft.noun)}</p>
          : <NewLink draft={draft} hasPage={value?.hasPage ?? true} maySite={value?.maySite ?? false}
              busy={busy} setBusy={setBusy} made={made} />}
      <section class="share-given" aria-labelledby="share-given">
        <h3 id="share-given">{WORDS.given}</h3>
        {!value && !given.error && <p role="status">{WORDS.loading}</p>}
        {given.error && <LoadError retry={given.reload}>{given.error}</LoadError>}
        {value && <Given links={value.links} noun={draft.noun}
          gone={(id) => given.set({ ...value, links: value.links.filter((link) => link.id !== id) })} />}
      </section>
    </Dialog>
  );
}

function NewLink({ draft, hasPage, maySite, busy, setBusy, made }: {
  draft: Draft; hasPage: boolean; maySite: boolean; busy: boolean; setBusy: (busy: boolean) => void;
  made: (link: PreviewLink & { url: string }) => void;
}) {
  const [wanted, want] = useState(false);
  const whole = maySite && (wanted || !hasPage);
  const [days, setDays] = useState(7);
  const [password, setPassword] = useState('');
  const [comments, setComments] = useState(false);
  const errors = useFieldErrors();
  useUnsaved(!!password);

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
      made(await makeLink(draft, whole, { days, comments, ...(password && { password }) }));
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
      <label class="share-choice">
        <input type="checkbox" checked={comments} disabled={busy} onChange={(e) => setComments(e.currentTarget.checked)} />
        <span>{WORDS.comments}</span>
      </label>
      <div class="share-actions">
        {errors.rest()}
        <Button variant="primary" type="submit" aria-disabled={busy || undefined}>{busy ? WORDS.making : WORDS.make}</Button>
      </div>
    </form>
  );
}

/** The address, for the only time that it is known. */
function Ready({ url }: { url: string }) {
  const field = useRef<HTMLInputElement>(null);
  const [note, setNote] = useState('');
  const [copied, setCopied] = useState(false);
  useUnsaved(!copied, SHOWN_ONCE);
  useEffect(() => field.current?.select(), []);
  async function copy() {
    try {
      await navigator.clipboard.writeText(url);
      setCopied(true);
      setNote(WORDS.copied);
    } catch {
      field.current?.select();
      setNote(WORDS.copyFailed);
    }
  }
  return (
    <section class="share-ready" aria-labelledby="share-ready">
      <h3 id="share-ready">{WORDS.ready}</h3>
      <p>{WORDS.readyHint}</p>
      <Input ref={field} readOnly aria-label={WORDS.address} value={url}
        onFocus={(e) => e.currentTarget.select()} onCopy={() => setCopied(true)} />
      <div class="share-actions">
        <span role="status">{note}</span>
        <a class="g-button g-button--secondary" href={url} target="_blank" rel="noopener noreferrer">{WORDS.look}</a>
        <Button variant="primary" onClick={() => void copy()}>{WORDS.copy}</Button>
      </div>
    </section>
  );
}

function Given({ links, noun, gone }: { links: PreviewLink[]; noun: string; gone: (id: string) => void }) {
  const [asking, ask] = useState('');
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState('');
  const [error, setError] = useState('');
  const list = useRef<HTMLDivElement>(null);

  async function withdraw(id: string) {
    setBusy(true);
    setNote('');
    setError('');
    try {
      await withdrawLink(id);
      ask('');
      gone(id);
      setNote(WORDS.withdrawn);
      // Its button went with it.
      list.current?.focus();
    } catch (cause) {
      setError(messageOf(cause));
    } finally {
      setBusy(false);
    }
  }
  return (
    <div ref={list} tabIndex={-1}>
      <p role="status" class="share-note">{note}</p>
      {!links.length && !note && <p>{WORDS.none}</p>}
      {links.length > 0 && (
        <ul>
          {links.map((link) => (
            <li key={link.id} data-ended={!link.works || undefined}>
              <div>
                <strong>{WORDS.scope(link, noun)}{WORDS.extras(link) && <small> · {WORDS.extras(link)}</small>}</strong>
                <small>{WORDS.state(link)}</small>
                <small>{WORDS.by(link)}</small>
              </div>
              {link.mayWithdraw && asking !== link.id && (
                <Button aria-label={WORDS.withdrawNamed(link)} onClick={() => { setError(''); ask(link.id); }}>{WORDS.withdraw}</Button>
              )}
              {asking === link.id && (
                <div class="share-sure" role="group" aria-label={WORDS.withdrawNamed(link)}>
                  <p>{WORDS.sure}</p>
                  {error && <p role="alert" class="field-error">{error}</p>}
                  <div class="share-actions">
                    <Button autoFocus disabled={busy} onClick={() => ask('')}>{WORDS.keep}</Button>
                    <Button variant="danger" disabled={busy} onClick={() => void withdraw(link.id)}>{WORDS.withdraw}</Button>
                  </div>
                </div>
              )}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
