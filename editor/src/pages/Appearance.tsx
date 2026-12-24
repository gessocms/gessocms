import { useEffect, useState } from 'preact/hooks';
import { request, RequestError } from '../api/request';
import { can } from '../state/role';
import { Button, Input } from '../ui/controls';
import { fieldProblem, useFieldErrors, type Problem } from '../ui/fieldErrors';
import { useUnsaved } from '../ui/unsaved';
import { addressHint, loadAddresses, type Addresses } from './addresses';
import { withApproval } from './approvals';
import { Goal, PickLink, type Chosen } from './Goal';
import { lookWords as words } from '../words/look';
import { SiteHeader } from './SiteHeader';
import { ThemeLook } from './ThemeLook';
import { history as historyWords } from '../words/history';
import type { PickedImage } from '../media/api';
import type { Node } from '../state/types';

type Picker = typeof import('../media/MediaPicker').MediaPicker;
function loadPicker(): Promise<{ MediaPicker: Picker }> {
  const url = './media.js';
  return import.meta.env.DEV ? import('../media/MediaPicker') : import(/* @vite-ignore */ url);
}

export type Component = { name: string; node: Node; placement: 'library' | 'header' | 'footer' };
type Link = { label: string; href: string; depth: number };
export type Theme = { font: string; ink: string; paper: string; accent?: string; spacing: number };
export type Data = {
  revision: number;
  components: Component[];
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
const blank: Data = { revision: 0, components: [], links: [], theme: null };

/** Empty string clears saved custom head HTML; `null` means keep the previous value. */
export function headHtmlFromInput(value: string): string {
  return value;
}

/** Like the server, start a site that shows nothing yet with the header Gesso draws. */
export function withLook(doc: Data): Data {
  const shows = doc.theme || doc.links.length || doc.components.length || doc.webfont_url || doc.webfont_family;
  return doc.look || shows ? doc : { ...doc, look: 1 };
}

const LINK_HINT = 'Start with / for a page of this site, or with https://.';
function linkWorks(href: string): boolean {
  if (/[\s\\]/.test(href) || href.startsWith('//')) return false;
  return href.startsWith('/') || (href.startsWith('https://') && URL.canParse(href));
}

/** The first field the server would refuse, which it does without naming one. */
export function appearanceProblem(draft: Data): Problem | null {
  const named = (value: string) => !!value.trim() && [...value].length <= 60;
  for (const [i, component] of draft.components.entries()) {
    if (!named(component.name)) return { field: `components.${i}`, message: 'Give this component a name of up to 60 characters.' };
  }
  for (const [i, link] of draft.links.entries()) {
    if (!named(link.label)) return { field: `links.${i}.label`, message: 'Give this link a label of up to 60 characters.' };
    if (!linkWorks(link.href)) return { field: `links.${i}.href`, message: LINK_HINT };
  }
  const button = draft.header?.button;
  if (button && !named(button.label)) return { field: 'header.label', message: 'Give the button a label of up to 60 characters.' };
  if (button && !linkWorks(button.href) && !/^mailto:[^\s\\"'<>]+$/.test(button.href)) {
    return { field: 'header.href', message: 'Start with / for a page of this site, or with https:// or mailto:.' };
  }
  for (const key of ['ink', 'paper', 'accent'] as const) {
    const color = draft.theme?.[key];
    if (color !== undefined && !/^#[\da-f]{6}$/i.test(color)) {
      return { field: `theme.${key}`, message: 'Use a hex color with six digits, such as #18181b.' };
    }
  }
  if (draft.favicon && !/^\/media\/[\da-f]{64}\.\w+$/.test(draft.favicon.trim())) {
    return { field: 'favicon', message: 'Choose an image from the media library.' };
  }
  return null;
}

/** Where visitors load the saved web font from. */
export function fontStatus(font: Webfont | null | undefined): string {
  if (!font) return '';
  if (font.css)
    return `Served from your own site: ${font.files} ${font.files === 1 ? 'file' : 'files'}, ${Math.ceil(font.bytes / 1024)} KB. Visitors never contact the font service.`;
  return `Loaded from the font service. ${font.reason ?? ''}`.trim();
}
export function Appearance({ tab, siteId, writer }: { tab: string; siteId: string; writer: boolean }) {
  const [ready, setReady] = useState(false),
    [draft, setDraft] = useState<Data>(blank),
    [error, setError] = useState(''),
    [busy, setBusy] = useState(false),
    [dirty, setDirty] = useState(false),
    [Components, setComponents] = useState<typeof import('./Components').Components | null>(null),
    [Picker, setPicker] = useState<Picker | null>(null),
    [known, setKnown] = useState<Addresses>(),
    [typing, type] = useState(''),
    [notice, say] = useState(''),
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
      .catch(() => setError('Could not load appearance settings.'));
  }, [api]);
  useEffect(() => {
    if (tab !== 'Components') return;
    const url = './components.js';
    (import.meta.env.DEV ? import('./Components') : import(/* @vite-ignore */ url)).then(
      (m) => setComponents(() => m.Components),
      () => setError('Could not load components. Reload to try again.'),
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
      return send(async () => ({
        value: { ...draft, ...await request<Data>(`/sites/${encodeURIComponent(siteId)}/menu`, { method: 'PUT', body: { revision, links } }) },
      }));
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
        say(words.published);
      }
    } catch (e) {
      const status = e instanceof RequestError && e.code !== 'other_account' ? e.status : 0;
      errors.fail(status === 409 ? new Error(words.moved)
        : status === 400 ? new Error(words.fields)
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
  const current = !!draft.look;
  return (
    <div class="appearance">
      {error && <p role="alert">{error}</p>}
      <fieldset disabled={!may || busy || !ready}>
      {tab === 'Components' ? (
        Components ? (
          <Components draft={draft} change={change} errors={errors} />
        ) : (
          <p role="status">Loading components…</p>
        )
      ) : tab === 'Navigation' ? (
        <section>
          <h1>{words.menu}</h1>
          <p>{words.menuHint}</p>
          {ready && !draft.links.length && <p>{words.empty}</p>}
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
              <Input placeholder="Label" maxLength={60}
                aria-label="Link label"
                value={l.label}
                onInput={(e) => {
                  const a = [...draft.links];
                  a[i] = { ...l, label: e.currentTarget.value };
                  change({ ...draft, links: a });
                }}
                {...errors.at(`links.${i}.label`)}
              />
              <Goal name="Link destination" value={l.href} input={goal.props}
                change={(href, label) => {
                  const a = [...draft.links];
                  a[i] = { ...l, href, label: l.label || label.slice(0, 60) };
                  change({ ...draft, links: a });
                }}
              />
              <Button
                aria-label={words.up}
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
                aria-label={words.down}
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
                {l.depth ? words.notUnder : words.under}
              </Button>
              <Button
                variant="danger"
                onClick={() => change({ ...draft, links: draft.links.filter((_, j) => j !== i) })}
              >
                {words.remove}
              </Button>
              {errors.note(`links.${i}.label`)}
              {goal.note}
            </div>;
          })}
          <PickLink disabled={draft.links.length >= 40}
            choose={({ href, label }) => add({ href, label: label.slice(0, 60) })}
            type={() => add({ href: '', label: '' })}
          >
            {words.add}
          </PickLink>
          {designer && <SiteHeader draft={draft} current={current} change={change} errors={errors}
            goal={destination('header.href', draft.header?.button?.href ?? '')} />}
        </section>
      ) : (
        <section>
          <ThemeLook siteId={siteId} draft={draft} dirty={dirty} current={current} change={change} errors={errors} />
          <h2>Favicon</h2>
          <p>Pick an image from the media library. Published pages link it as the site icon.</p>
          <div class="ap-row">
            <Input
              aria-label="Favicon path"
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
              Choose from library
            </Button>
            {draft.favicon ? (
              <Button variant="danger" onClick={() => change({ ...draft, favicon: null })}>
                Remove
              </Button>
            ) : null}
            {errors.note('favicon')}
          </div>
          <h2>Webfont</h2>
          <p>
            Paste the stylesheet address from Google Fonts, Bunny Fonts, Fontshare or Adobe Fonts. Gesso copies the
            font to your site, except Adobe’s, whose licence does not allow it.
          </p>
          <label>
            Stylesheet URL{' '}
            <Input
              aria-label="Webfont stylesheet URL"
              style={{ flex: 1 }}
              value={draft.webfont_url ?? ''}
              placeholder="https://fonts.googleapis.com/css2?family=Newsreader"
              onInput={(e) => change({ ...draft, webfont_url: e.currentTarget.value || null })}
              {...errors.at('webfont_url')}
            />
            {errors.note('webfont_url')}
          </label>
          <label>
            Family{' '}
            <Input
              aria-label="Webfont family"
              value={draft.webfont_family ?? ''}
              placeholder="Filled in when you save"
              onInput={(e) => change({ ...draft, webfont_family: e.currentTarget.value || null })}
            />
          </label>
          {draft.webfont_url && draft.webfont && !dirty ? (
            <p>
              {fontStatus(draft.webfont)}{' '}
              {!draft.webfont.css && (
                <Button onClick={fetchFont}>Try again</Button>
              )}
            </p>
          ) : null}
          {owner ? (
            <>
              <h2>Custom head HTML</h2>
              <p>
                Owner only. For meta and verification tags. Add analytics by ID in Analytics → Services instead of
                pasting a script.
              </p>
              <label>
                Head HTML{' '}
                <textarea
                  class="g-input"
                  aria-label="Custom head HTML"
                  rows={6}
                  maxlength={8192}
                  value={draft.head_html ?? ''}
                  placeholder={'<meta name="google-site-verification" content="…">'}
                  onInput={(e) => change({ ...draft, head_html: headHtmlFromInput(e.currentTarget.value) })}
                />
              </label>
              {draft.removed?.length && !dirty ? (
                <div role="status">
                  <p>These tags were not saved:</p>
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
        </section>
      )}
      </fieldset><div class="ap-save">
        {errors.rest()}
        <span role="status">{!ready ? error || words.loading : dirty ? words.open : notice || words.live}</span>
        {designer && <Button disabled={!ready || busy || dirty} title={dirty ? words.historyFirst : undefined} onClick={() => void loadHistory()}>{words.history}</Button>}
        {may && <Button variant="primary" disabled={!dirty || busy} onClick={save}>
          {busy ? words.publishing : words.publish}
        </Button>}
      </div>
      {Look && <Look siteId={siteId} now={draft} close={() => openLook(null)} restored={(value) => {
        setDraft(withLook(value));
        openLook(null);
        say(historyWords.look.restored);
      }} />}
    </div>
  );
}
