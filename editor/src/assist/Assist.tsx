import { render, type ComponentChildren } from 'preact';
import { useEffect, useId, useLayoutEffect, useRef, useState } from 'preact/hooks';
import { request } from '../api/request';
import { Button, Dialog, Input, Select } from '../ui/controls';
import type { Answer, Want } from './offer';
import { talk, usedText, type Use } from './talk';
import { Trouble } from './Trouble';
import './assist.css';
import { t } from '../words';

/** What a text can be turned into, with the word that the model gets for it. */
const TONES: [string, string][] = [
  ['friendly', t('assist.Assist.tone.friendly')],
  ['factual', t('assist.Assist.tone.factual')],
  ['warm', t('assist.Assist.tone.warm')],
  ['formal', t('assist.Assist.tone.formal')],
  ['simple', t('assist.Assist.tone.simple')],
];
const LANGUAGES = ['ar', 'cs', 'da', 'de', 'el', 'en', 'es', 'fi', 'fr', 'he', 'hi', 'hu', 'id', 'it', 'ja', 'ko', 'nl', 'no', 'pl', 'pt', 'pt-BR', 'ro', 'ru', 'sv', 'tr', 'uk', 'vi', 'zh-Hans', 'zh-Hant'];
const names = (language: string) => {
  const list = new Intl.DisplayNames(language, { type: 'language' });
  return LANGUAGES.map((tag) => [list.of(tag) ?? tag, tag]).sort((a, b) => a[0].localeCompare(b[0]));
};

/** This stands beside the page, not in it, and `useId` counts from the start in each of the two. */
const useOwnId = () => 'assist-' + useId();

type How = 'write' | 'shorten' | 'fix' | 'tone' | 'translate';
const HOWS: [How, string][] = [
  ['shorten', t('assist.Assist.shorten')],
  ['fix', t('assist.Assist.fix')],
  ['tone', t('assist.Assist.tone')],
  ['translate', t('assist.Assist.translate')],
  ['write', t('assist.Assist.write')],
];

/** One question after the other, each with its answer. */
function useTalk() {
  const [state, set] = useState<{ busy: boolean; text: string; again?: boolean; done?: Record<string, unknown>; used?: Use; cause?: unknown }>({ busy: false, text: '' });
  const running = useRef<AbortController | undefined>(undefined);
  const site = useRef<string | undefined>(undefined);
  const stop = () => {
    running.current?.abort();
    set({ busy: false, text: '' });
  };
  useEffect(() => () => running.current?.abort(), []);
  const ask = async (body: Record<string, unknown>) => {
    running.current?.abort();
    const { signal } = (running.current = new AbortController());
    set({ busy: true, text: '' });
    try {
      site.current ??= globalThis.__gesso?.store.getState().page?.siteId ?? (await request<{ sites: { id: string }[] }>('/sites', { signal })).sites[0].id;
      const { done, used } = await talk(site.current, body, {
        signal,
        text: (piece) => signal.aborted || set((now) => ({ ...now, text: now.text + piece })),
        again: () => signal.aborted || set({ busy: true, text: '', again: true }),
      });
      if (!signal.aborted) set({ busy: false, text: '', done, used });
    } catch (cause) {
      if (!signal.aborted) set({ busy: false, text: '', cause, used: (cause as { used?: Use }).used });
    }
  };
  return { ...state, ask, stop, site };
}
type Talk = ReturnType<typeof useTalk>;

/** What comes while it is written, and whatever went wrong. */
function Coming({ talk, retry }: { talk: Talk; retry?: () => void }) {
  const end = useRef<HTMLDivElement>(null);
  useEffect(() => end.current?.scrollIntoView?.({ block: 'nearest' }), [talk.text]);
  return (
    <>
      <p class="assist-state" role="status">{talk.busy ? (talk.again ? t('assist.Assist.again') : t('assist.Assist.writing')) : ''}</p>
      {/* Not read out piece by piece: the finished answer is. */}
      {talk.busy && talk.text && <div class="assist-answer is-coming" aria-hidden="true">{talk.text}<div ref={end} /></div>}
      {!!talk.cause && <Trouble cause={talk.cause}>{retry && <Button onClick={retry}>{t('ui.loaded.try_again')}</Button>}</Trouble>}
    </>
  );
}

function Foot({ talk, children }: { talk: Talk; children?: ComponentChildren }) {
  return (
    <footer class="assist-foot">
      {!!talk.used && talk.used.read + talk.used.written > 0 && <small>{usedText(talk.used)}</small>}
      {talk.busy ? <Button onClick={talk.stop}>{t('assist.Assist.cancel')}</Button> : children}
    </footer>
  );
}

type Close = (answer?: Answer) => void;

/** Write a text, or turn the one that is there into another. */
function Text({ want, close }: { want: Extract<Want, { what: 'text' }>; close: Close }) {
  const { form = 'rich' } = want;
  const bare = form === 'rich' ? !new DOMParser().parseFromString(want.text, 'text/html').body.textContent?.trim() : !want.text.trim();
  const talk = useTalk();
  const [how, choose] = useState<How | undefined>(bare ? 'write' : undefined);
  const [to, set] = useState({ tone: TONES[0][0], language: '' });
  const [wish, say] = useState('');
  const id = useOwnId();
  const result = useRef<HTMLDivElement>(null);
  const { html, text } = talk.done ?? {};
  const answer = typeof html === 'string' ? html : typeof text === 'string' ? text : undefined;
  useEffect(() => void (answer && result.current?.focus()), [answer]);
  const ask = (way: How) => talk.ask({
    do: 'text', how: way, form, text: want.text, about: want.about?.slice(0, 200),
    ...(way === 'tone' && { to: to.tone }),
    // The model knows every language by its English name.
    ...(way === 'translate' && { to: to.language.trim() }),
    ...(way === 'write' && { prompt: wish.trim() }),
  });
  const pick = (way: How) => {
    talk.stop();
    choose(way);
    // Nothing else has to be said.
    if (way === 'shorten' || way === 'fix') void ask(way);
  };
  const says = how === 'write' || how === 'tone' || how === 'translate';
  // In a formatted text it goes in beside what is there. Anything else has room for one text.
  const adds = how === 'write' && form === 'rich';
  const ready = how === 'write' ? !!wish.trim() : how !== 'translate' || !!to.language.trim();
  return (
    <Dialog title={want.part ? t('assist.Assist.part') : bare ? t('assist.Assist.write') : t('assist.Assist.text')} class="assist" onDismiss={() => close()}>
      {!bare && (
        <div class="assist-ways" role="group" aria-label={t('assist.Assist.what')}>
          {HOWS.map(([way, label], at) => <Button key={way} autofocus={!at} aria-pressed={how === way} onClick={() => pick(way)}>{label}</Button>)}
        </div>
      )}
      {says && (
        <form onSubmit={(e) => {
          e.preventDefault();
          if (ready && how) void ask(how);
        }}>
          {how === 'write' && <label for={id}>{t('assist.Assist.wish')}
            <textarea id={id} class="g-input" rows={3} maxLength={3000} value={wish} autofocus onInput={(e) => say(e.currentTarget.value)} />
          </label>}
          {how === 'tone' && <label>{t('assist.Assist.which')}
            <Select value={to.tone} onChange={(e) => set({ ...to, tone: e.currentTarget.value })}>
              {TONES.map(([value, label]) => <option key={value} value={value}>{label}</option>)}
            </Select>
          </label>}
          {how === 'translate' && <label>{t('assist.Assist.language')}
            <Input list={id + '-languages'} value={to.language} maxLength={60} autocomplete="off" autofocus onInput={(e) => set({ ...to, language: e.currentTarget.value })} />
            <datalist id={id + '-languages'}>{names('en').map(([name, tag]) => <option key={tag} value={name} />)}</datalist>
          </label>}
          <Button type="submit" variant={answer ? 'secondary' : 'primary'} disabled={talk.busy || !ready}>{answer ? t('assist.Assist.another') : t('assist.Assist.suggest')}</Button>
        </form>
      )}
      <Coming talk={talk} retry={() => how && void ask(how)} />
      {/* The server has cleaned formatted text like everything that is stored. */}
      {answer !== undefined && <div
        ref={result} class={`assist-answer ${form === 'rich' ? 'rt-text' : 'is-plain'}`} role="region" tabIndex={0} aria-label={t('assist.Assist.answer')}
        {...(form === 'rich' ? { dangerouslySetInnerHTML: { __html: answer } } : { children: answer })}
      />}
      <Foot talk={talk}>
        {answer !== undefined && <>
          {!says && how && <Button onClick={() => void ask(how)}>{t('assist.Assist.another')}</Button>}
          <Button variant="primary" onClick={() => close({ text: answer, added: adds })}>{adds && !bare ? t('assist.Assist.add') : t('assist.Assist.use')}</Button>
        </>}
      </Foot>
    </Dialog>
  );
}

/** One short text that somebody goes over before it is used. */
function Line({ body, title, label, most, keep = true, close }: { body: Record<string, unknown>; title: string; label: string; most: number; keep?: boolean; close: Close }) {
  const talk = useTalk();
  const [text, type] = useState('');
  const field = useRef<HTMLTextAreaElement>(null);
  const start = () => void talk.ask(body);
  useEffect(start, []);
  useEffect(() => {
    if (typeof talk.done?.text !== 'string') return;
    type(talk.done.text);
    field.current?.focus();
  }, [talk.done]);
  return (
    <Dialog title={title} class="assist" onDismiss={() => close()}>
      <Coming talk={talk} retry={start} />
      {talk.done && !keep && <p class="assist-answer" role="status">{text}</p>}
      {talk.done && keep && <label>{label}
        <textarea ref={field} class="g-input" rows={4} maxLength={most} value={text} onInput={(e) => type(e.currentTarget.value)} />
      </label>}
      <Foot talk={talk}>
        {talk.done && <>
          <Button onClick={start}>{t('assist.Assist.another')}</Button>
          {keep ? <Button variant="primary" disabled={!text.trim()} onClick={() => close({ text: text.trim() })}>{t('assist.Assist.use')}</Button> : <Button variant="primary" onClick={() => close()}>{t('assist.Assist.done')}</Button>}
        </>}
      </Foot>
    </Dialog>
  );
}

/** A page or a post that was not there. It is a draft, and can go again at once. */
function Draft({ want, close }: { want: Extract<Want, { what: 'page' | 'entry' }>; close: Close }) {
  const talk = useTalk();
  const [wish, say] = useState('');
  const [failed, fail] = useState<unknown>();
  const [going, go] = useState(false);
  const field = useRef<HTMLTextAreaElement>(null);
  const open = useRef<HTMLButtonElement>(null);
  const id = useOwnId();
  useLayoutEffect(() => field.current?.focus(), []);
  const { done } = talk;
  useEffect(() => void (done && open.current?.focus()), [done]);
  const start = () => void talk.ask(want.what === 'page' ? { do: 'page', prompt: wish.trim() } : { do: 'entry', collection: want.collection, prompt: wish.trim() });
  const leave = async (step: () => Promise<unknown>) => {
    go(true);
    fail(undefined);
    try {
      await step();
    } catch (cause) {
      fail(cause);
      go(false);
    }
  };
  const show = () => leave(async () => {
    await globalThis.__gesso?.flushPersist();
    location.assign(typeof done!.page === 'string' ? '?page=' + encodeURIComponent(done!.page) : '?item=' + encodeURIComponent(String(done!.item)));
  });
  const drop = () => leave(async () => {
    await request(`/sites/${encodeURIComponent(talk.site.current!)}/ai/drafts/${encodeURIComponent(String(done!.change))}`, { method: 'DELETE' });
    talk.stop();
    go(false);
  });
  const notes = Array.isArray(done?.notes) ? done.notes.filter((note): note is string => typeof note === 'string') : [];
  return (
    <Dialog title={want.what === 'page' ? t('assist.Assist.page') : t('assist.Assist.entry', { one: want.one })} class="assist" onDismiss={() => !going && close()}>
      {!done && <form onSubmit={(e) => {
        e.preventDefault();
        if (wish.trim() && !talk.busy) start();
      }}>
        <label for={id}>{want.what === 'page' ? t('assist.Assist.pageAbout') : t('assist.Assist.entryAbout')}</label>
        <textarea ref={field} id={id} class="g-input" rows={5} maxLength={3000} value={wish} readOnly={talk.busy} aria-describedby={id + '-hint'} onInput={(e) => say(e.currentTarget.value)} />
        <small id={id + '-hint'}>{t('assist.Assist.facts')}</small>
        {!talk.busy && !talk.cause && <Button type="submit" variant="primary" disabled={!wish.trim()}>{t('assist.Assist.draft')}</Button>}
      </form>}
      <Coming talk={talk} retry={wish.trim() ? start : undefined} />
      {done && <div class="assist-made">
        <p><strong>{t('assist.Assist.ready', { title: String(done.title) })}</strong> {t('assist.Assist.isDraft')}</p>
        {notes.map((note) => <p key={note}>{note}</p>)}
      </div>}
      {!!failed && <Trouble cause={failed} />}
      <Foot talk={talk}>
        {done && <>
          <Button variant="danger" disabled={going} onClick={() => void drop()}>{t('assist.Assist.discard')}</Button>
          <button ref={open} type="button" class="g-button g-button--primary" disabled={going} onClick={() => void show()}>{t('assist.Assist.open')}</button>
        </>}
      </Foot>
    </Dialog>
  );
}

function Asked({ want, close }: { want: Want; close: Close }) {
  switch (want.what) {
    case 'text':
      return <Text want={want} close={close} />;
    case 'picture':
      return <Line body={{ do: 'picture', media: want.media }} title={t('assist.Assist.picture')} label={t('assist.Assist.shows')} most={300} close={close} />;
    case 'summary':
      return <Line keep={want.keep} body={{ do: 'summary', [want.kind]: want.id }} title={t('assist.Assist.summary')} label={t('assist.Assist.forReviewer')} most={1000} close={close} />;
    default:
      return <Draft want={want} close={close} />;
  }
}

/** Loaded on demand as `assets/assist.js`, when somebody with a key asks for help. */
export function ask(want: Want): Promise<Answer | undefined> {
  const place = document.body.appendChild(document.createElement('div'));
  return new Promise((resolve) => {
    const close: Close = (answer) => {
      render(null, place);
      place.remove();
      resolve(answer);
    };
    render(<Asked want={want} close={close} />, place);
  });
}
