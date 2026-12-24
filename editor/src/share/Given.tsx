import type { ComponentChildren } from 'preact';
import { useRef, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { Button } from '../ui/controls';
import { Problem } from '../ui/loaded';
import { withdrawLink, type PreviewLink } from './api';
import { WORDS } from './words';
import './share.css';

/** Links that are out, with the way to end them. */
export function Given({ links, name, fresh, gone }: {
  links: PreviewLink[];
  /** What a link shows. */
  name: (link: PreviewLink) => ComponentChildren;
  /** The link that was made just now. */
  fresh?: string;
  gone: (id: string) => void;
}) {
  const [asking, ask] = useState('');
  const [along, take] = useState(false);
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState('');
  const [error, setError] = useState('');
  const list = useRef<HTMLDivElement>(null);

  async function withdraw(id: string) {
    setBusy(true);
    setNote('');
    setError('');
    try {
      const first = await withdrawLink(id, along);
      ask('');
      gone(id);
      setNote(WORDS.done(first, along));
      // Its button went with it.
      list.current?.focus();
    } catch (cause) {
      setError(messageOf(cause));
    } finally {
      setBusy(false);
    }
  }
  return (
    <div class="share-list" ref={list} tabIndex={-1}>
      <p role="status" class="share-note">{note}</p>
      {!links.length && !note && <p>{WORDS.none}</p>}
      {links.length > 0 && (
        <ul>
          {links.map((link) => (
            <li key={link.id} data-ended={!link.works || link.hidden || undefined}>
              <div>
                <strong>{name(link)}{WORDS.extras(link) && <small> · {WORDS.extras(link)}</small>}</strong>
                {link.note && <span>{WORDS.for} <bdi>{link.note}</bdi></span>}
                <small>{link.id === fresh && <b>{WORDS.fresh} </b>}{WORDS.state(link)}</small>
                <small>{WORDS.by(link)}</small>
              </div>
              {link.mayWithdraw && asking !== link.id && (
                <Button aria-label={WORDS.withdrawNamed(link)} onClick={() => { setError(''); take(false); ask(link.id); }}>{WORDS.withdraw}</Button>
              )}
              {asking === link.id && (
                <div class="share-sure" role="group" aria-label={WORDS.withdrawNamed(link)}>
                  <p>{WORDS.sure}</p>
                  {link.talks > 0 && (link.mayDeleteTalks ? (
                    <label class="share-choice">
                      <input type="checkbox" checked={along} disabled={busy} onChange={(e) => take(e.currentTarget.checked)} />
                      <span>{WORDS.along(link.talks)}<small>{WORDS.alongHint}</small></span>
                    </label>
                  ) : <p>{WORDS.stay}</p>)}
                  {error && <Problem>{error}</Problem>}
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
