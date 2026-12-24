import { useEffect, useState } from 'preact/hooks';
import { request, RequestError } from '../api/request';
import { PartsLeft } from '../publish/PartsLeft';
import { can } from '../state/role';
import { Button, Input } from '../ui/controls';
import { fieldProblem, useFieldErrors, type Problem } from '../ui/fieldErrors';
import { useUnsaved } from '../ui/unsaved';
import { addressHint, loadAddresses, type Addresses } from './addresses';
import { withApproval } from './approvals';
import { Goal, PickLink, type Chosen } from './Goal';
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
  header?: { show: boolean; center: boolean; line: boolean; button?: { label: string; href: string } };
  footer?: { show: boolean; text: string; menu: boolean };
  favicon?: string | null;
  webfont_url?: string | null;
  webfont_family?: string | null;
  head_html?: string | null;
  /** Set by the server when it stores the font. */
  webfont?: Webfont | null;
  /** Head tags the last save left out. */
  removed?: { tag: string; reason: string }[];
};
type Webfont = { css?: string; files: number; bytes: number; reason?: string };
const blank: Data = { revision: 0, links: [], theme: null };

/** Empty string clears saved custom head HTML; `null` means keep the previous value. */
export function headHtmlFromInput(value: string): string {
  return value;
}

/** Like the server, start a site that shows nothing yet with the header Gesso draws. */
export function withLook(doc: Data): Data {
  const shows = doc.theme || doc.links.length || doc.around || doc.webfont_url || doc.webfont_family;
  return doc.look || shows ? doc : { ...doc, look: 1 };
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
  if (button && !linkWorks(button.href) && !/^mailto:[^\s\\"'<>]+$/.test(button.href)) {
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
    [error, setError] = useState(''),
    [busy, setBusy] = useState(false),
    [dirty, setDirty] = useState(false),
    [SharedParts, setSharedParts] = useState<typeof import('./SharedParts').SharedParts | null>(null),
    [View, setView] = useState<typeof import('../look/Look').Look | null>(null),
    [Picker, setPicker] = useState<Picker | null>(null),
    [known, setKnown] = useState<Addresses>(),
    [typing, type] = useState(''),
    [notice, say] = useState(''),
    [left, leave] = useState<{ id: string; title: string }[]>([]),
    [Look, openLook] = useState<typeof import('./LookHistory').LookHistory | null>(null);
  const errors = useFieldErrors();
  useUnsaved(dirty);
  const owner = can('manageSettings');
  const designer = can('manageAppearance');
  // Whoever publishes pages may lead visitors to them.
  const may = tab === 'Navigation' ? writer && can('publish') : writer && designer;
  const api = `/api/editor/sites/${encodeURIComponent(siteId)}/appearance`;
  useEffect(() => {
    fetch(api)
      .then((r) => {
        if (!r.ok) throw Error();
        return r.json();
      })
      .then((d: Data) => {
        setReady(true);
        setDraft(withLook(d));
      })
      .catch(() => setError(t('pages.Appearance.could_not_load_appearance_settings')));
  }, [api]);
  useEffect(() => {
    if (tab !== 'Components') return;
    const url = './sharedParts.js';
    (import.meta.env.DEV ? import('./SharedParts') : import(/* @vite-ignore */ url)).then(
      (m) => setSharedParts(() => m.SharedParts),
      () => setError(t('pages.Appearance.could_not_load_the_shared')),
    );
  }, [tab]);
  useEffect(() => {
    if (tab !== 'Themes') return;
    const url = './look.js';
    (import.meta.env.DEV ? import('../look/Look') : import(/* @vite-ignore */ url)).then(
      (m) => setView(() => m.Look),
      () => setError(t('pages.Appearance.could_not_load_the_colours')),
    );
  }, [tab]);
  useEffect(() => {
    if (tab !== 'Navigation') return;
    const c = new AbortController();
    // Without them the links still work. Only the hints are missing.
    loadAddresses(c.signal).then(setKnown, () => {});
    return () => c.abort();
  }, [tab]);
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
  const add = (link: Chosen) => {
    change({ ...draft, links: [...draft.links, { ...link, depth: 0 }] });
    // The dialog gives the cursor back to the button first.
    setTimeout(() => [...document.querySelectorAll<HTMLElement>('[aria-label="Link label"]')].at(-1)?.focus());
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
        say(t('pages.look.published'));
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
      <div class="ap-row">
        <Input
          aria-label={t('pages.Appearance.favicon_path')}
          value={draft.favicon ?? ''}
          placeholder="/media/…"
          onInput={(e) => change({ ...draft, favicon: e.currentTarget.value || null })}
          {...errors.at('favicon')}
        />
        <Button
          onClick={() => {
            void loadPicker().then((m) => setPicker(() => m.MediaPicker));
          }}
        >
          {t('pages.Appearance.choose_from_library')}
        </Button>
        {draft.favicon ? (
          <Button variant="danger" onClick={() => change({ ...draft, favicon: null })}>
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
          aria-label={t('pages.Appearance.webfont_stylesheet_url')}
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
          aria-label={t('pages.Appearance.webfont_family')}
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
        <>
          <h2>{t('pages.Appearance.custom_head_html')}</h2>
          <p>
            {t('pages.Appearance.owner_only_for_meta_and')}
          </p>
          <label>
            {t('pages.Appearance.head_html')}{' '}
            <textarea
              class="g-input"
              aria-label={t('pages.Appearance.custom_head_html')}
              rows={6}
              maxlength={8192}
              value={draft.head_html ?? ''}
              placeholder={'<meta name="google-site-verification" content="…">'}
              onInput={(e) => change({ ...draft, head_html: headHtmlFromInput(e.currentTarget.value) })}
            />
          </label>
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
        </>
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
  return <>
    {Look && <Look siteId={siteId} now={draft} close={() => openLook(null)} restored={(value) => {
      setDraft(withLook(value));
      openLook(null);
      say(t('versions.history.look.restored'));
      nameParts(value);
    }} />}
    <div class="appearance">
      {error && <p role="alert">{error}</p>}
      {tab === 'Themes' ? (
        View && ready ? (
          <View siteId={siteId} draft={draft} dirty={dirty} current={current} may={may && !busy} designer={designer} change={change} errors={errors}>{more()}</View>
        ) : (
          !error && <p role="status">{t('pages.look.loading')}</p>
        )
      ) : (
      <fieldset disabled={!may || busy || !ready}>
      {tab === 'Components' ? (
        SharedParts ? (
          <SharedParts siteId={siteId} writer={writer} draft={draft} change={change} />
        ) : (
          <p role="status">{t('pages.Appearance.loading_shared_parts')}</p>
        )
      ) : tab === 'Navigation' ? (
        <section>
          <h1>{t('pages.settingsTabs.navigation')}</h1>
          <p>{t('pages.look.menuHint')}</p>
          {ready && !draft.links.length && <p>{t('pages.look.empty')}</p>}
          {draft.links.map((l, i) => {
            const goal = destination(`links.${i}.href`, l.href);
            return <div class={'ap-row' + (l.depth ? ' nested' : '')} draggable={may}
              onDragStart={e => e.dataTransfer?.setData('application/x-gesso-link',String(i))}
              onDragOver={e => e.preventDefault()}
              onDrop={e => {
                e.preventDefault();
                const from = Number.parseInt(e.dataTransfer?.getData('application/x-gesso-link') || '',10);
                if (!may || busy || !draft.links[from]) return;
                const links = [...draft.links];
                links.splice(i,0,...links.splice(from,1));
                change({...draft,links});
              }}>
              <Input placeholder={t('pages.Appearance.label')} maxLength={60}
                aria-label={t('pages.Appearance.link_label')}
                value={l.label}
                onInput={(e) => {
                  const a = [...draft.links];
                  a[i] = { ...l, label: e.currentTarget.value };
                  change({ ...draft, links: a });
                }}
                {...errors.at(`links.${i}.label`)}
              />
              <Goal name={t('pages.Appearance.link_destination')} value={l.href} input={goal.props}
                change={(href, label) => {
                  const a = [...draft.links];
                  a[i] = { ...l, href, label: l.label || label.slice(0, 60) };
                  change({ ...draft, links: a });
                }}
              />
              <Button
                aria-label={t('pages.look.up')}
                disabled={!i}
                onClick={() => {
                  const a = [...draft.links];
                  [a[i - 1], a[i]] = [a[i], a[i - 1]];
                  change({ ...draft, links: a });
                }}
              >
                ↑
              </Button>
              <Button
                aria-label={t('pages.look.down')}
                disabled={i === draft.links.length - 1}
                onClick={() => {
                  const a = [...draft.links];
                  [a[i + 1], a[i]] = [a[i], a[i + 1]];
                  change({ ...draft, links: a });
                }}
              >
                ↓
              </Button>
              <Button
                disabled={!i} aria-pressed={!!l.depth}
                onClick={() => {
                  const a = [...draft.links];
                  a[i] = { ...l, depth: l.depth ? 0 : 1 };
                  change({ ...draft, links: a });
                }}
              >
                {l.depth ? t('pages.look.notUnder') : t('pages.look.under')}
              </Button>
              <Button
                variant="danger"
                onClick={() => change({ ...draft, links: draft.links.filter((_, j) => j !== i) })}
              >
                {t('pages.look.remove')}
              </Button>
              {errors.note(`links.${i}.label`)}
              {goal.note}
            </div>;
          })}
          <PickLink disabled={draft.links.length >= 40}
            choose={({ href, label }) => add({ href, label: label.slice(0, 60) })}
            type={() => add({ href: '', label: '' })}
          >
            {t('pages.look.add')}
          </PickLink>
          {designer && <SiteHeader draft={draft} current={current} change={change} errors={errors}
            goal={destination('header.href', draft.header?.button?.href ?? '')} />}
        </section>
      ) : null}
      </fieldset>)}<div class="ap-save">
        {errors.rest()}
        <span role="status">{!ready ? error || t('pages.look.loading') : dirty ? t('pages.look.open') : notice || t('pages.look.live')}{!dirty && !!left.length && <> <PartsLeft parts={left} /></>}</span>
        {designer && <Button disabled={!ready || busy || dirty} title={dirty ? t('pages.look.historyFirst') : undefined} onClick={() => void loadHistory()}>{t('pages.look.history')}</Button>}
        {may && <Button variant="primary" disabled={!dirty || busy} onClick={save}>
          {busy ? t('pages.look.publishing') : t('pages.look.publish')}
        </Button>}
      </div>
    </div>
  </>;
}
