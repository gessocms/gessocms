import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { assisted } from '../assist/offer';
import { talk, usedText, type Use } from '../assist/talk';
import { blockName } from '../blocks/registry';
import { RichTextField } from '../richtext/Lazy';
import { can } from '../state/role';
import { Button, Input } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { Badge, Skeleton } from '../ui/kit';
import { LoadError, Problem, useLoaded } from '../ui/loaded';
import { announce } from '../ui/notice';
import { follow } from '../ui/route';
import { Screen } from '../ui/Screen';
import { useUnsaved } from '../ui/unsaved';
import { editorOf, placeOf, readPair, savePair, startPair, type Kind, type Pair, type Said, type Texts } from './api';
import { drawn, isBlank, lacking, lackText, withBlocks } from './blocks';
import { chunks } from './chunks';
import { stateOf } from './state';
import { t } from '../words';

/** What a text is called: of the page itself, of a field, or of the block that has it. */
function nameOf({ key, kind, name }: Said): string {
  const own: Record<string, string> = {
    $title: t('languages.Translate.title'),
    '$seo.title': t('collections.words.search_title'),
    '$seo.description': t('collections.words.search_description'),
    '$seo.social_title': t('collections.words.social_title'),
    '$seo.social_description': t('collections.words.social_description'),
  };
  if (own[key]) return own[key]!;
  if (kind === 'empty') return t('languages.Translate.empty_list');
  if (name) return name;
  return key.endsWith('.alt') ? t('languages.Translate.picture') : blockName(kind);
}

const HAS_BLOCKS = /<(p|h\d|ul|ol|table|blockquote|figure|pre|hr|aside|details)[\s>]/i;

const dirOf = (rtl: boolean) => (rtl ? 'rtl' : 'ltr');

/** One page, item, shared part or design of the main language, and its translation beside it, text by text. */
export function Translate({ kind, id, lang, siteId, back }: { kind: Kind; id: string; lang: string; siteId: string; back: string }) {
  const { value: pair, error, reload, set } = useLoaded((signal) => readPair(kind, id, lang, signal), [kind, id, lang]);
  const all = { label: t('pages.settingsTabs.languages'), href: back, onClick: follow };
  if (error) return <Screen back={all}><LoadError retry={reload}>{error}</LoadError></Screen>;
  if (!pair) return <Screen back={all}><Skeleton rows label={t('languages.Languages.loading')} /></Screen>;
  return <Sides {...{ kind, id, siteId, pair, set, back: all }} />;
}

/** Texts that are filled in and not stored. */
type Draft = Record<string, string>;

function Sides({ kind, id, siteId, pair, set, back }: {
  kind: Kind; id: string; siteId: string; pair: Pair; set: (pair: Pair) => void;
  back: { label: string; href: string; onClick: (event: MouseEvent) => void };
}) {
  const { original, own, texts } = pair;
  const writer = can('edit');
  const [draft, write] = useState<Draft>({});
  /** Those that the AI wrote and nobody has touched since. */
  const [proposed, propose] = useState<ReadonlySet<string>>(new Set());
  const [slug, setSlug] = useState(own?.slug ?? '');
  const [busy, wait] = useState(false);
  /** Those that began with what the original says. Until somebody writes in one, it is no translation. */
  const [begun, begin] = useState<ReadonlySet<string>>(new Set());
  /** Formatted texts start anew with what came from somewhere else. */
  const [round, again] = useState(0);
  const errors = useFieldErrors();
  const moved = slug !== (own?.slug ?? '');
  const untouched = ({ key, text }: Said) => begun.has(key) && draft[key] === text;
  const written = texts.filter((one) => one.key in draft && !untouched(one));
  const changed = moved || written.length > 0;
  useUnsaved(changed);
  const nowOf = (one: Said) => draft[one.key] ?? one.now ?? '';
  const put = (key: string, text: string) => {
    errors.clear();
    write((old) => ({ ...old, [key]: text }));
    propose((old) => (old.has(key) ? new Set([...old].filter((one) => one !== key)) : old));
  };

  /** Something else than the person typed goes into a formatted text. */
  const fill = (key: string, html: string) => {
    put(key, html);
    again((n) => n + 1);
  };

  async function save(layout?: boolean) {
    if (busy || ai.stop || (own && !changed && !layout)) return;
    wait(true);
    errors.clear();
    const said: Texts = Object.fromEntries(written.map(({ key, seen }) => [key, { text: draft[key]!, seen }]));
    // The server takes so many at once.
    const keys = Object.keys(said);
    const first = Object.fromEntries(keys.slice(0, 200).map((key) => [key, said[key]!]));
    const address = moved && slug.trim() ? { slug: slug.trim() } : {};
    try {
      let next = own
        ? await savePair(kind, id, pair.lang, { revision: own.revision, texts: layout ? {} : first, ...(layout ? { layout } : address) })
        : await startPair(kind, id, pair.lang, { texts: first, ...address });
      for (let at = 200; at < keys.length && !layout; at += 200) {
        next = await savePair(kind, id, pair.lang, { revision: next.own!.revision, texts: Object.fromEntries(keys.slice(at, at + 200).map((key) => [key, said[key]!])) });
      }
      if (!layout) {
        write(Object.fromEntries(texts.filter(untouched).map(({ key, text }) => [key, text])));
        propose(new Set());
        setSlug(next.own?.slug ?? '');
      }
      again((n) => n + 1);
      set(next);
      announce(t('languages.Translate.saved'));
    } catch (cause) {
      errors.fail(cause);
    }
    wait(false);
  }

  const ai = useProposals(siteId, pair, (key, text) => {
    write((old) => ({ ...old, [key]: text }));
    propose((old) => new Set([...old, key]));
  }, () => again((n) => n + 1));
  const open = texts.filter((one) => one.state !== 'done' && !(one.key in draft));
  const missing = texts.filter(({ state }) => state === 'missing').length;
  const outdated = texts.filter(({ state }) => state === 'outdated').length;
  const lacks = useMemo(() => texts.filter((one) => one.rich && one.now !== null && lacking(one.text, one.now).length).length, [texts]);
  const { tone, words } = stateOf({ own, texts: texts.length, missing, outdated, lacking: lacks, state: missing ? 'missing' : outdated || own?.layout || lacks ? 'outdated' : 'done' });
  return (
    <Screen class="lang-screen" title={own?.title || original.title} back={back} actions={<>
      {own && <a class="g-button" href={editorOf(original.kind, own.id)}>{t('languages.Translate.open')}</a>}
      {/* Not disabled while there is nothing to save, or the focus would be lost with every save. */}
      {writer && <Button variant="primary" aria-disabled={busy || !!ai.stop || (!!own && !changed) || undefined} onClick={() => void save()}>
        {busy ? t('pages.Site.saving') : own ? t('languages.Translate.save') : t('languages.Translate.start')}
      </Button>}
    </>}>
      <div class="lang-head">
        <p>
          {t('languages.Translate.from', { title: original.outside ? original.title : <a href={editorOf(original.kind, original.id)}>{original.title}</a>, from: original.name, to: pair.name })}{' '}
          <Badge tone={tone}>{words}</Badge>
        </p>
        <p>{own ? t('languages.Translate.what_happens') : t('languages.Translate.not_there')}</p>
        {errors.rest()}
        {own?.layout && <div class="lang-note">
          <p>{t('languages.Translate.other_layout')}</p>
          {writer && <Button disabled={busy || written.length > 0} title={written.length ? t('languages.Translate.save_first') : undefined} onClick={() => void save(true)}>{t('languages.Translate.take_layout')}</Button>}
        </div>}
        {pair.shared.some(({ state }) => state !== 'done') && <div class="lang-note">
          <p>{t('languages.Translate.shared')}</p>
          <ul>{pair.shared.filter(({ state }) => state !== 'done').map((part) => (
            <li key={part.id}><a href={placeOf(pair.lang, { of: 'parts', translate: { kind: 'page', id: part.id } })} onClick={follow}>{part.title}</a></li>
          ))}</ul>
        </div>}
        {writer && assisted() && (open.length > 0 || ai.stop) && <div class="lang-ai">
          {ai.stop ? <><span role="status">{t('languages.Translate.writing', { done: ai.done, of: ai.of })}</span> <Button onClick={ai.stop}>{t('languages.Translate.stop')}</Button></>
            : <Button disabled={busy} onClick={() => void ai.start(open)}>{t('languages.Translate.suggest', { count: open.length })}</Button>}
          <small>{t('languages.Translate.suggest_how')}</small>
        </div>}
        {ai.used && <p role="status">{usedText(ai.used)}</p>}
        {ai.problem && <Problem>{ai.problem}</Problem>}
      </div>
      {original.slug !== null && original.slug !== '' && <label class="lang-slug">
        {t('languages.Translate.address')}
        <span><span>{pair.before}</span><Input value={slug} disabled={!writer || busy} placeholder={own ? '' : t('languages.Translate.from_title')} onInput={(e) => { errors.clear(); setSlug(e.currentTarget.value); }} {...errors.at('slug')} /></span>
        {errors.note('slug')}
      </label>}
      <div class="lang-names" aria-hidden="true"><span>{original.name}</span><span>{pair.name}</span></div>
      <ol class="lang-texts">
        {texts.map((one) => (
          <Row key={one.key} {...{ one, pair, put, fill, writer, busy, round, errors }} now={nowOf(one)} drafted={one.key in draft} proposed={proposed.has(one.key)} untouched={untouched(one)}
            begin={() => begin((old) => new Set([...old, one.key]))} />
        ))}
      </ol>
      {!texts.length && <p>{t('languages.Translate.no_texts')}</p>}
    </Screen>
  );
}

type RowProps = {
  one: Said; now: string; pair: Pair; writer: boolean; busy: boolean; round: number; errors: ReturnType<typeof useFieldErrors>;
  drafted: boolean; proposed: boolean; untouched: boolean;
  put: (key: string, text: string) => void; fill: (key: string, html: string) => void; begin: () => void;
};

/**
 * One text and its translation. With hundreds of them, only the one that somebody writes in is drawn
 * again. So what it gets to call must not remember the state of the screen.
 */
function Row({ one, now, pair, writer, busy, round, errors, drafted, proposed, untouched, put, fill, begin }: RowProps) {
  const wrong = !!errors.note(`texts.${one.key}`);
  const original = useMemo(() => one.rich && drawn(one.text), [one]);
  return useMemo(() => {
    const label = nameOf(one);
    const from = { dir: dirOf(pair.original.rtl) } as const;
    return (
      <li>
        <div class="lang-original">
          <small>{label}</small>
          {one.rich ? <div {...from} class="lang-rich gesso-rich" dangerouslySetInnerHTML={{ __html: original as string }} /> : <p {...from}>{one.text}</p>}
        </div>
        <div class="lang-own">
          <Side one={one} now={now} label={t('languages.Translate.in', { label, name: pair.name })} put={put} disabled={!writer || busy} round={`${round}`} side={{ lang: pair.lang, dir: dirOf(pair.rtl) }} errors={errors} />
          {one.rich && <Blocks one={one} now={now} fill={writer && !busy ? fill : undefined} begin={begin} untouched={untouched} />}
          {proposed ? <Badge tone="plan">{t('languages.Translate.suggestion')}</Badge>
            : one.state === 'outdated' && !drafted && <span class="lang-old">
              <Badge tone="warn">{t('languages.Translate.original_changed')}</Badge>
              {writer && <button type="button" class="content-link" disabled={busy} onClick={() => put(one.key, now)}>{t('languages.Translate.still_right')}</button>}
            </span>}
        </div>
      </li>
    );
  }, [one, now, pair, writer, busy, round, wrong && errors, drafted, proposed, untouched, assisted()]);
}

/** What stands in the original beside the words, and the way to have it here too. */
function Blocks({ one, now, fill, begin, untouched }: { one: Said; now: string; fill?: (key: string, html: string) => void; begin: () => void; untouched: boolean }) {
  if (untouched) return <p class="lang-lack" role="status">{t('languages.Translate.begun')}</p>;
  const lack = lacking(one.text, now);
  if (isBlank(now)) {
    if (!fill || !(lack.length || HAS_BLOCKS.test(one.text))) return null;
    return (
      <div class="lang-lack">
        <Button onClick={() => { begin(); fill(one.key, one.text); }}>{t('languages.Translate.begin')}</Button>
        <small>{lack.length ? t('languages.Translate.begin_with', { blocks: lackText(lack) }) : t('languages.Translate.begin_how')}</small>
      </div>
    );
  }
  if (!lack.length) return null;
  return (
    <div class="lang-lack is-open" role="status">
      <p>{t('languages.Translate.lacks', { blocks: lackText(lack) })}</p>
      {fill && <Button onClick={() => fill(one.key, withBlocks(one.text, now))}>{t('languages.Translate.add_blocks')}</Button>}
    </div>
  );
}

function Side({ one, now, label, put, disabled, round, side, errors }: {
  one: Said; now: string; label: string; put: (key: string, text: string) => void; disabled: boolean; round: string;
  side: { lang: string; dir: 'ltr' | 'rtl' }; errors: ReturnType<typeof useFieldErrors>;
}) {
  const field = `texts.${one.key}`;
  if (one.rich)
    return (
      <div {...side}>
        <RichTextField key={round} label={label} value={now} bare={one.kind !== 'field' && !HAS_BLOCKS.test(one.text)} disabled={disabled} onChange={(html) => put(one.key, html)} />
        {errors.note(field)}
      </div>
    );
  return (
    <>
      <textarea class="g-input" {...side} aria-label={label} rows={Math.min(8, 1 + Math.floor(one.text.length / 60) + one.text.split('\n').length - 1)} value={now} disabled={disabled}
        onInput={(e) => put(one.key, one.lines ? e.currentTarget.value : e.currentTarget.value.replace(/\s*\n\s*/g, ' '))} {...errors.at(field)} />
      {errors.note(field)}
    </>
  );
}

/** Ask the AI for texts. What it says goes into the fields, and stays there until the person saves it. */
function useProposals(siteId: string, pair: Pair, found: (key: string, text: string) => void, over: () => void) {
  const [state, set] = useState<{ stop?: () => void; done: number; of: number; problem: string; used?: Use }>({ done: 0, of: 0, problem: '' });
  const asking = useRef<AbortController | null>(null);
  useEffect(() => () => asking.current?.abort(), []);
  async function start(texts: Said[]) {
    const { signal } = (asking.current = new AbortController());
    const stop = () => asking.current?.abort();
    let done = 0;
    set({ stop, done, of: texts.length, problem: '' });
    let used: Use | undefined;
    let problem = '';
    try {
      for (const some of chunks(texts)) {
        const answer = await talk(siteId, { do: 'texts', about: pair.original.title, to: pair.name, texts: some.map(({ text, rich }) => ({ text, rich })) }, { signal, text: () => {}, again: () => {} });
        const said = Array.isArray(answer.done.texts) ? answer.done.texts : [];
        some.forEach(({ key }, at) => typeof said[at] === 'string' && found(key, said[at]));
        done += some.length;
        used = answer.used ?? used;
        set({ stop, done, of: texts.length, problem: '' });
      }
    } catch (cause) {
      if (!signal.aborted) problem = messageOf(cause);
    }
    if (done) over();
    set({ done, of: texts.length, problem, used });
  }
  return { ...state, start };
}
