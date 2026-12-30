import { useEffect, useRef, useState } from 'preact/hooks';
import { request, RequestError } from '../api/request';
import { PartsLeft } from '../publish/PartsLeft';
import { can } from '../state/role';
import { Button, Input } from '../ui/controls';
import { fieldProblem, useFieldErrors, type Problem } from '../ui/fieldErrors';
import { Skeleton } from '../ui/kit';
import { LoadError, startAgain } from '../ui/loaded';
import { useSearch } from '../ui/route';
import { Screen } from '../ui/Screen';
import { useUnsaved } from '../ui/unsaved';
import { addressHint, loadAddresses, unknownIn, type Addresses } from './addresses';
import { More } from '../publish/More';
import { withApproval } from './approvals';
import { MenuLinks } from './MenuLinks';
import { SiteHeader } from './SiteHeader';
import type { Own } from '../look/names';
import type { PickedImage } from '../media/api';
import type { SharedPart } from '../parts/parts';
import { t } from '../words';

type Picker = typeof import('../media/MediaPicker').MediaPicker;
function loadPicker(): Promise<{ MediaPicker: Picker }> {
  const url = './media.js';
  return import.meta.env.DEV ? import('../media/MediaPicker') : import(/* @vite-ignore */ url);
}

/** Ids of the shared parts on every page, from top to bottom. */
export type Around = { header: string[]; footer: string[] };
type Link = { label: string; href: string; depth: number };
export type Theme = { font: string; ink: string; paper: string; accent?: string; spacing: number };
export type Data = {
  revision: number;
  around?: Around;
  /** Names and styles of the site. Absent when it has none of its own. */
  design?: Own;
  /** Those to store with the next change. Absent leaves them as they are. */
  own?: Own;
  links: Link[];
  theme: Theme | null;
  /** Absent on a site from before Gesso drew a header from the theme. */
  look?: number;
  header?: { show: boolean; center: boolean; line: boolean; logo?: string; modes?: boolean; languages?: boolean; button?: { label: string; href: string } };
  footer?: { show: boolean; text: string; menu: boolean };
  favicon?: string | null;
  webfont_url?: string | null;
  webfont_family?: string | null;
  head_html?: string | null;
  /** Set by the server when it stores the font. */
  webfont?: Webfont | null;
  /** Head tags the last save left out. */
  removed?: { tag: string; reason: string }[];
  /** Nobody sees any of it yet, because no page is online. */
  offline?: boolean;
  /** The site has more than one language. */
  several?: boolean;
};
type Webfont = { css?: string; files: number; bytes: number; reason?: string };
const blank: Data = { revision: 0, links: [], theme: null };

/** Empty string clears saved custom head HTML; `null` means keep the previous value. */
export function headHtmlFromInput(value: string): string {
  return value;
}

/** `CURRENT_LOOK` in appearance.rs: how a new site is drawn. */
export const LOOK = 2;

/** Like the server, start a site that shows nothing yet with the header Gesso draws. */
export function withLook(doc: Data): Data {
  const shows = doc.theme || doc.links.length || doc.around || doc.webfont_url || doc.webfont_family;
  return doc.look || shows ? doc : { ...doc, look: LOOK };
}

/** The shared parts around every page with something that visitors do not see yet. */
export async function partsBehind(site: string, around?: Around): Promise<{ id: string; title: string }[]> {
  const ids = [...around?.header ?? [], ...around?.footer ?? []];
  if (!ids.length) return [];
  const { parts } = await request<{ parts: SharedPart[] }>(`/sites/${encodeURIComponent(site)}/parts`);
  const behind = ({ public: live, pending }: SharedPart['standing']) => !live || pending !== 'none';
  return parts.filter(({ id, standing }) => ids.includes(id) && behind(standing)).map(({ id, name }) => ({ id, title: name }));
}

const LINK_HINT = t('pages.Appearance.start_with_for_a_page');
function linkWorks(href: string): boolean {
  if (/[\s\\]/.test(href) || href.startsWith('//')) return false;
  return href.startsWith('/') || (href.startsWith('https://') && URL.canParse(href));
}

/** The first field the server would refuse, which it does without naming one. */
export function appearanceProblem(draft: Data): Problem | null {
  const named = (value: string) => !!value.trim() && [...value].length <= 60;
  for (const [i, link] of draft.links.entries()) {
    if (!named(link.label)) return { field: `links.${i}.label`, message: t('pages.Appearance.give_this_link_a_label') };
    if (!linkWorks(link.href)) return { field: `links.${i}.href`, message: LINK_HINT };
  }
  const button = draft.header?.button;
  if (button && !named(button.label)) return { field: 'header.label', message: t('pages.Appearance.give_the_button_a_label') };
  if (button && !linkWorks(button.href) && !/^(mailto|tel):[^\s\\"'<>]+$/.test(button.href)) {
    return { field: 'header.href', message: t('pages.Appearance.start_with_for_a_page_2') };
  }
  for (const key of ['ink', 'paper', 'accent'] as const) {
    const color = draft.theme?.[key];
    if (color !== undefined && !/^#[\da-f]{6}$/i.test(color)) {
      return { field: `theme.${key}`, message: t('pages.Appearance.use_a_hex_color_with') };
    }
  }
  if (draft.favicon && !/^\/media\/[\da-f]{64}\.\w+$/.test(draft.favicon.trim())) {
    return { field: 'favicon', message: t('pages.Appearance.choose_an_image_from_the') };
  }
  return null;
}

/** Where visitors load the saved web font from. */
export function fontStatus(font: Webfont | null | undefined): string {
  if (!font) return '';
  if (font.css)
    return t('pages.Appearance.served_from_your_own_site', { files: font.files, value: font.files === 1 ? t('pages.Appearance.file') : t('pages.Appearance.files'), ceil: Math.ceil(font.bytes / 1024) });
  return t('pages.Appearance.loaded_from_the_font_service', { reason: font.reason ?? '' }).trim();
}
export function Appearance({ tab, siteId, writer }: { tab: string; siteId: string; writer: boolean }) {
  const [ready, setReady] = useState(false),
    [draft, setDraft] = useState<Data>(blank),
    [failed, fail] = useState(false),
    [attempt, again] = useState(0),
    /** The part of the editor for this screen did not come. */
    [lost, lose] = useState(false),
    [busy, setBusy] = useState(false),
    [dirty, setDirty] = useState(false),
    [SharedParts, setSharedParts] = useState<typeof import('./SharedParts').SharedParts | null>(null),
    [View, setView] = useState<typeof import('../look/Look').Look | null>(null),
    [Picker, setPicker] = useState<Picker | null>(null),
    [known, setKnown] = useState<Addresses>(new Map()),
    [tries, tryAgain] = useState(0),
    [typing, type] = useState(''),
    [notice, say] = useState(''),
    [left, leave] = useState<{ id: string; title: string }[]>([]),
    [offline, setOffline] = useState(false),
    [Look, openLook] = useState<typeof import('./LookHistory').LookHistory | null>(null);
  const errors = useFieldErrors();
  useUnsaved(dirty);
  // The button that was pressed has nothing to do any more. The keyboard goes on from what came of it.
  const said = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    if (notice && !busy && document.activeElement === document.body) said.current?.focus({ preventScroll: true });
  }, [notice, busy]);
  const owner = can('manageSettings');
  const designer = can('manageAppearance');
  // Whoever publishes pages may lead visitors to them.
  const may = tab === 'Navigation' ? writer && can('publish') : writer && designer;
  const api = `/api/editor/sites/${encodeURIComponent(siteId)}/appearance`;
  useEffect(() => {
    fail(false);
    fetch(api)
      .then((r) => {
        if (!r.ok) throw Error();
        return r.json();
      })
      .then((d: Data) => {
        setReady(true);
        setOffline(!!d.offline);
        setDraft(withLook(d));
      })
      .catch(() => fail(true));
  }, [api, attempt]);
  // Somebody asked for one field of this screen.
  const at = new URLSearchParams(useSearch()).get('at');
  useEffect(() => {
    if (ready && at) document.getElementById('menu-' + at)?.scrollIntoView({ block: 'start' });
  }, [ready, at]);
  useEffect(() => {
    if (tab !== 'Components') return;
    const url = './sharedParts.js';
    (import.meta.env.DEV ? import('./SharedParts') : import(/* @vite-ignore */ url)).then(
      (m) => setSharedParts(() => m.SharedParts),
      () => lose(true),
    );
  }, [tab]);
  useEffect(() => {
    if (tab !== 'Themes') return;
    const url = './look.js';
    (import.meta.env.DEV ? import('../look/Look') : import(/* @vite-ignore */ url)).then(
      (m) => setView(() => m.Look),
      () => lose(true),
    );
  }, [tab]);
  // An address that somebody is still typing is not asked about.
  const goals = [...draft.links.map((link, i) => [`links.${i}.href`, link.href]), ['header.href', draft.header?.button?.href ?? '']];
  const open = tab !== 'Navigation' ? '' : unknownIn(goals.map(([field, href]) => (field === typing ? '' : href)), known).join();
  useEffect(() => {
    if (!open) return;
    const c = new AbortController();
    // Without them the links still work. Only the hints are missing.
    loadAddresses(siteId, open.split(','), c.signal).then((found) => setKnown((old) => new Map([...old, ...found])), () => {});
    // Until they are known: once more when the line is back, or somebody comes back to this screen.
    const back = () => void (document.hidden || tryAgain((n) => n + 1));
    document.addEventListener('visibilitychange', back, { signal: c.signal });
    addEventListener('online', back, { signal: c.signal });
    return () => c.abort();
  }, [siteId, open, tries]);
  /** Where a link leads, below its field once somebody is done typing. */
  const destination = (field: string, href: string) => {
    const hint = typing === field ? '' : addressHint(href, known);
    const id = `hint-${field}`;
    return {
      props: {
        onFocus: () => type(field),
        onBlur: () => type(''),
        ...errors.at(field, hint ? id : undefined),
      },
      note: errors.note(field) ?? (hint && <small id={id} class="ap-hint">{hint}</small>),
    };
  };
  const change = (d: Data) => {
    if (d.links[0]?.depth) d.links[0] = {...d.links[0], depth:0};
    setDraft(d);
    setDirty(true);
    say('');
    leave([]);
    errors.clear();
  };
  const path = '/sites/' + encodeURIComponent(siteId) + '/appearance';
  const save = () => {
    const problem = appearanceProblem(draft);
    if (problem) return errors.fail(fieldProblem(problem.field, problem.message));
    if (!designer) {
      const { revision, links } = draft;
      return send(() =>
        withApproval('publish', { siteId, kind: 'appearance.update', change: draft }, async (extra) => (
          { ...draft, ...await request<Data>(`/sites/${encodeURIComponent(siteId)}/menu`, { method: 'PUT', headers: extra, body: { revision, links } }) }
        )),
      );
    }
    return send(() =>
      withApproval('manageAppearance', { siteId, kind: 'appearance.update', change: draft }, (extra) =>
        request<Data>(path, { method: 'PUT', headers: extra, body: draft }),
      ),
    );
  };
  // Pages look the same whoever serves the font, so this needs no approval.
  const fetchFont = () =>
    send(async () => ({ value: await request<Data>(path + '/webfont', { method: 'POST', body: {} }) }));
  async function send(change: () => Promise<{ value: Data } | undefined>) {
    setBusy(true);
    errors.clear();
    try {
      const saved = await change();
      // Not saved means it was sent for review or given up: keep the edits here.
      if (saved) {
        setReady(true);
        setDraft(saved.value);
        setDirty(false);
        say(offline ? t('pages.look.ready') : t('pages.look.published'));
        nameParts(saved.value);
      }
    } catch (e) {
      const status = e instanceof RequestError && !['other_account', 'in_use'].includes(e.code) ? e.status : 0;
      errors.fail(status === 409 ? new Error(t('pages.look.moved'))
        : status === 400 ? new Error(t('pages.look.fields'))
        : e);
    } finally {
      setBusy(false);
    }
  }
  async function loadHistory() {
    const url = './lookHistory.js';
    const { LookHistory }: typeof import('./LookHistory') = import.meta.env.DEV ? await import('./LookHistory') : await import(/* @vite-ignore */ url);
    openLook(() => LookHistory);
  }
  // It went online either way, so nobody has to know when this fails.
  const nameParts = ({ around }: Data) => void partsBehind(siteId, around).then(leave, () => {});
  const current = !!draft.look;
  /** What a browser and other services get besides the look. */
  const more = () => <>
      <h2>{t('pages.Appearance.favicon')}</h2>
      <p>{t('pages.Appearance.pick_an_image_from_the')}</p>
      <div class="ap-row ap-tab-picture">
        {draft.favicon && <img src={draft.favicon} alt="" />}
        <Button
          onClick={() => {
            void loadPicker().then((m) => setPicker(() => m.MediaPicker));
          }}
        >
          {t('pages.Appearance.choose_from_library')}
        </Button>
        {draft.favicon ? (
          <Button onClick={() => change({ ...draft, favicon: null })}>
            {t('pages.Appearance.remove')}
          </Button>
        ) : null}
        {errors.note('favicon')}
      </div>
      <h2>{t('pages.Appearance.webfont')}</h2>
      <p>
        {t('pages.Appearance.paste_the_stylesheet_address_from')}
      </p>
      <label>
        {t('pages.Appearance.stylesheet_url')}{' '}
        <Input
          style={{ flex: 1 }}
          value={draft.webfont_url ?? ''}
          placeholder="https://fonts.googleapis.com/css2?family=Newsreader"
          onInput={(e) => change({ ...draft, webfont_url: e.currentTarget.value || null })}
          {...errors.at('webfont_url')}
        />
        {errors.note('webfont_url')}
      </label>
      <label>
        {t('pages.Appearance.family')}{' '}
        <Input
          value={draft.webfont_family ?? ''}
          placeholder={t('pages.look.familyLater')}
          onInput={(e) => change({ ...draft, webfont_family: e.currentTarget.value || null })}
        />
      </label>
      {draft.webfont_url && draft.webfont && !dirty ? (
        <p>
          {fontStatus(draft.webfont)}{' '}
          {!draft.webfont.css && (
            <Button onClick={fetchFont}>{t('pages.Appearance.try_again')}</Button>
          )}
        </p>
      ) : null}
      {owner ? (
        <details class="look-further" open={!!draft.head_html || !!draft.removed?.length}>
          <summary>{t('pages.Appearance.head_html')}</summary>
          <p>{t('pages.Appearance.owner_only_for_meta_and')}</p>
          <textarea
            class="g-input"
            aria-label={t('pages.Appearance.head_html')}
            rows={6}
            maxlength={8192}
            value={draft.head_html ?? ''}
            placeholder={'<meta name="google-site-verification" content="…">'}
            onInput={(e) => change({ ...draft, head_html: headHtmlFromInput(e.currentTarget.value) })}
          />
          {draft.removed?.length && !dirty ? (
            <div role="status">
              <p>{t('pages.Appearance.these_tags_were_not_saved')}</p>
              <ul>
                {draft.removed.map(({ tag, reason }) => (
                  <li>
                    <code>{tag}</code> {reason}
                  </li>
                ))}
              </ul>
            </div>
          ) : null}
        </details>
      ) : null}
      {Picker && (
        <Picker
          onPick={(image: PickedImage) => {
            change({ ...draft, favicon: image.src });
            setPicker(null);
          }}
          onClose={() => setPicker(null)}
        />
      )}
  </>;
  const part = tab === 'Components' ? !!SharedParts : tab !== 'Themes' || !!View;
  const locked = !may || busy;
  return (
    <Screen class="appearance" form={tab === 'Navigation'}
      about={tab === 'Themes' ? t('look.Look.one_change_here_reaches_every') : tab === 'Components' ? t('pages.SharedParts.a_shared_part_stands_on') : t('pages.look.menuHint')}>
      {Look && <Look siteId={siteId} now={draft} close={() => openLook(null)} restored={(value) => {
        setDraft(withLook(value));
        openLook(null);
        say(t('versions.history.look.restored'));
        nameParts(value);
      }} />}
      {failed ? <LoadError retry={() => again((n) => n + 1)}>{t('pages.Appearance.could_not_load_appearance_settings')}</LoadError>
        : lost ? <LoadError retry={startAgain}>{t('pages.frame.failed')}</LoadError>
        : !ready || !part ? <Skeleton rows label={t('pages.look.loading')} />
        : <>
          {View && tab === 'Themes' && (
            <View siteId={siteId} draft={draft} dirty={dirty} offline={offline} current={current} may={!locked} designer={designer} change={change} errors={errors}>{more()}</View>
          )}
          {SharedParts && tab === 'Components' && (
            <fieldset disabled={locked}><SharedParts siteId={siteId} writer={writer} draft={draft} change={change} /></fieldset>
          )}
          {tab === 'Navigation' && (
            <fieldset disabled={locked}>
              <MenuLinks draft={draft} change={change} errors={errors} goal={destination} />
              {designer && <SiteHeader draft={draft} current={current} change={change} errors={errors}
                goal={destination('header.href', draft.header?.button?.href ?? '')} />}
            </fieldset>
          )}
          {dirty && can('edit') && <More title={t('pages.Appearance.put_it_in_a_release')} class="put-in">
            {({ PutIn }) => <PutIn siteId={siteId} entries={() => ({ change: { kind: 'appearance.update', document: draft } })} put={() => {
              setDirty(false);
              again((n) => n + 1);
              say(t('pages.Appearance.it_is_in_the_release'));
            }} />}
          </More>}
          <div class="ap-save" data-still={!dirty && !notice || undefined}>
            {errors.rest()}
            <span role="status" tabIndex={-1} ref={said}>{dirty ? t('pages.look.open') : notice || (offline || tab === 'Components' ? '' : t('pages.look.live'))}{!dirty && !!left.length && <> <PartsLeft parts={left} /></>}</span>
            {designer && <Button disabled={busy || dirty} title={dirty ? t('pages.look.historyFirst') : undefined} onClick={() => void loadHistory()}>{t('pages.look.history')}</Button>}
            {may && <Button variant="primary" disabled={!dirty || busy} onClick={save}>
              {busy ? t('pages.look.publishing') : t('pages.look.publish')}
            </Button>}
          </div>
        </>}
    </Screen>
  );
}
