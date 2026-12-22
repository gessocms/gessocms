import { useEffect, useState } from 'preact/hooks';
import { request, RequestError } from '../api/request';
import { can } from '../state/role';
import { Button, Input, Select } from '../ui/controls';
import { fieldProblem, useFieldErrors, type Problem } from '../ui/fieldErrors';
import { useUnsaved } from '../ui/unsaved';
import { withApproval } from './approvals';
import type { PickedImage } from '../media/api';
import type { Node } from '../state/types';

type Picker = typeof import('../media/MediaPicker').MediaPicker;
function loadPicker(): Promise<{ MediaPicker: Picker }> {
  const url = './media.js';
  return import.meta.env.DEV ? import('../media/MediaPicker') : import(/* @vite-ignore */ url);
}

function blocks(node: Node): Node[] {
  return [node, ...node.children.flatMap(blocks)];
}
function describe(node: Node) {
  const props = node.props;
  const text = 'text' in props ? props.text : 'label' in props ? props.label : 'alt' in props ? props.alt : '';
  return node.kind + (text ? ' · ' + text.slice(0, 54) : '');
}
type Component = { name: string; node: Node; placement: 'library' | 'header' | 'footer' };
type Link = { label: string; href: string; depth: number };
type Theme = { font: 'system' | 'serif' | 'mono'; ink: string; paper: string; spacing: number };
type Data = {
  revision: number;
  components: Component[];
  links: Link[];
  theme: Theme | null;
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
  for (const key of ['ink', 'paper'] as const) {
    if (draft.theme && !/^#[\da-f]{6}$/i.test(draft.theme[key])) {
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
    [nodes, setNodes] = useState<Node[]>([]),
    [more, setMore] = useState(false),
    [draft, setDraft] = useState<Data>(blank),
    [error, setError] = useState(''),
    [busy, setBusy] = useState(false),
    [dirty, setDirty] = useState(false),
    [page, setPage] = useState(1),
    [pages, setPages] = useState<{id:string;name:string}[]>([]),
    [source, setSource] = useState(''),
    [block, setBlock] = useState(''),
    [name, setName] = useState(''),
    [Picker, setPicker] = useState<Picker | null>(null);
  const errors = useFieldErrors();
  useUnsaved(dirty || !!name.trim());
  const owner = can('manageSettings');
  const api = `/api/editor/sites/${encodeURIComponent(siteId)}/appearance`;
  useEffect(() => {
    fetch(api)
      .then((r) => {
        if (!r.ok) throw Error();
        return r.json();
      })
      .then((d: Data) => {
        setReady(true);
        setDraft(d);
      })
      .catch(() => setError('Could not load appearance settings.'));
  }, [api]);
  useEffect(() => {
    if (tab !== 'Components') return;
    const c = new AbortController();
    fetch('/api/editor/dashboard/pages?offset=' + (page - 1) * 12, { signal: c.signal })
      .then(r => { if (!r.ok) throw Error(); return r.json(); })
      .then(d => { setPages(d.pages); setMore(d.more); })
      .catch(() => { if (!c.signal.aborted) setError('Unable to load source pages.'); });
    return () => c.abort();
  }, [tab, page]);
  useEffect(() => {
    if (!source) return;
    const c = new AbortController();
    fetch('/api/editor/pages/' + encodeURIComponent(source), {signal:c.signal})
      .then(r => { if (!r.ok) throw Error(); return r.json(); })
      .then(d => { if (!c.signal.aborted) setNodes(blocks(d.root).slice(1)); })
      .catch(() => { if (!c.signal.aborted) setError('Unable to load blocks.'); });
    return () => c.abort();
  }, [source]);
  const selected = nodes.find(n => n.id === block);
  function pick(id:string) { setNodes([]); setBlock(''); setSource(id); }
  const change = (d: Data) => {
    if (d.links[0]?.depth) d.links[0] = {...d.links[0], depth:0};
    setDraft(d);
    setDirty(true);
    errors.clear();
  };
  const path = '/sites/' + encodeURIComponent(siteId) + '/appearance';
  const save = () => {
    const problem = appearanceProblem(draft);
    if (problem) return errors.fail(fieldProblem(problem.field, problem.message));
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
      }
    } catch (e) {
      const status = e instanceof RequestError ? e.status : 0;
      errors.fail(status === 409 ? new Error('Someone changed these settings. Reload the page to get the latest version.')
        : status === 400 ? new Error('Check component names, colors and links. Use /paths or https:// addresses.')
        : e);
    } finally {
      setBusy(false);
    }
  }
  const theme = draft.theme || { font: 'system', ink: '#18181b', paper: '#ffffff', spacing: 24 };
  return (
    <div class="appearance">
      {error && <p role="alert">{error}</p>}
      <fieldset disabled={!writer || busy || !ready}>
      {tab === 'Components' ? (
        <section>
          <h1>Components</h1>
          <p>Insert a copy with Build → Add block, or use it as a shared header or footer on every page.</p>
          <div class="ap-add">
            <Select
              aria-label="Source page"
              value={source}
              onChange={(e) => pick(e.currentTarget.value)}
            >
              <option value="">Choose source page</option>
              {pages.map((p) => (
                <option value={p.id}>{p.name}</option>
              ))}
            </Select>
            <Select aria-label="Block from source page" value={block} onChange={e => setBlock(e.currentTarget.value)}>
              <option value="">Choose a block</option>
              {nodes.map((n,i) => <option value={n.id}>{i+1}. {describe(n)}</option>)}
            </Select>
          </div>
          <div class="ap-add">
            <Input aria-label="New component name" maxLength={60} placeholder="Component name" value={name} onInput={e=>setName(e.currentTarget.value)} />
            <Button disabled={!selected || !name.trim() || draft.components.length >= 20}
              onClick={() => { if (selected) {
                change({...draft, components:[...draft.components,{name:name.trim(),node:selected,placement:'library'}]});
                setName('');
              }}}>Add block</Button>
          </div>
          <p>Insert a copy in Build → Add block. To update a global component, select its replacement above.</p>
          {draft.components.map((c, i) => (
            <div class="ap-row">
              <Input
                aria-label="Component name"
                maxlength={60}
                value={c.name}
                onInput={(e) => {
                  const a = [...draft.components];
                  a[i] = { ...c, name: e.currentTarget.value };
                  change({ ...draft, components: a });
                }}
                {...errors.at(`components.${i}`)}
              />
              <Select
                aria-label="Global placement"
                value={c.placement}
                onChange={(e) => {
                  const a = [...draft.components];
                  a[i] = { ...c, placement: e.currentTarget.value as Component['placement'] };
                  change({ ...draft, components: a });
                }}
              >
                <option value="library">Library only</option>
                <option value="header">Global header</option>
                <option value="footer">Global footer</option>
              </Select>
              <Button disabled={!selected} onClick={() => selected && change({...draft, components:draft.components.map(entry => entry === c ? {...entry,node:selected}:entry)})}>Replace</Button>
              <Button
                variant="danger"
                onClick={() =>
                  confirm(`Delete ${c.name}?`) &&
                  change({ ...draft, components: draft.components.filter((_, j) => j !== i) })
                }
              >
                Delete
              </Button>
              {errors.note(`components.${i}`)}
            </div>
          ))}
          <div class="ap-pages">
            <Button disabled={page===1} onClick={() => {pick(''); setPage(page-1)}}>Previous</Button>
            <span>Page {page}</span>
            <Button disabled={!more} onClick={() => {pick(''); setPage(page+1)}}>Next</Button>
          </div>
        </section>
      ) : tab === 'Navigation' ? (
        <section>
          <h1>Navigation</h1>
          <p>Saved menu changes go live on your published pages.</p>
          {draft.links.map((l, i) => (
            <div class={'ap-row' + (l.depth ? ' nested' : '')} draggable={writer}
              onDragStart={e => e.dataTransfer?.setData('application/x-gesso-link',String(i))}
              onDragOver={e => e.preventDefault()}
              onDrop={e => {
                e.preventDefault();
                const from = Number.parseInt(e.dataTransfer?.getData('application/x-gesso-link') || '',10);
                if (!writer || busy || !draft.links[from]) return;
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
              <Input
                aria-label="Link destination"
                value={l.href}
                onInput={(e) => {
                  const a = [...draft.links];
                  a[i] = { ...l, href: e.currentTarget.value };
                  change({ ...draft, links: a });
                }}
                {...errors.at(`links.${i}.href`)}
              />
              <Button
                aria-label="Move up"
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
                aria-label="Move down"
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
                disabled={!i} aria-pressed={!!l.depth} aria-label="Nest link"
                onClick={() => {
                  const a = [...draft.links];
                  a[i] = { ...l, depth: l.depth ? 0 : 1 };
                  change({ ...draft, links: a });
                }}
              >
                {l.depth ? 'Unnest' : 'Nest'}
              </Button>
              <Button
                variant="danger"
                onClick={() => change({ ...draft, links: draft.links.filter((_, j) => j !== i) })}
              >
                Remove
              </Button>
              {errors.note(`links.${i}.label`)}
              {errors.note(`links.${i}.href`)}
            </div>
          ))}
          <Button
            disabled={draft.links.length >= 40}
            onClick={() => change({ ...draft, links: [...draft.links, { label: '', href: '/', depth: 0 }] })}
          >
            Add link
          </Button>
        </section>
      ) : (
        <section>
          <h1>Theme</h1>
          <p>Saved theme changes go live on your published pages.</p>
          <label>
            Font{' '}
            <Select
              value={theme.font}
              onChange={(e) => change({ ...draft, theme: { ...theme, font: e.currentTarget.value as Theme['font'] } })}
            >
              <option value="system">System</option>
              <option value="serif">Serif</option>
              <option value="mono">Mono</option>
            </Select>
          </label>
          {(['ink', 'paper'] as const).map((k) => (
            <label>
              {k === 'ink' ? 'Text color' : 'Paper color'}{' '}
              <Input
                type="color"
                value={theme[k]}
                onInput={(e) => change({ ...draft, theme: { ...theme, [k]: e.currentTarget.value } })}
              />
              <Input
                aria-label={k === 'ink' ? 'Text color, hex value' : 'Paper color, hex value'}
                value={theme[k]}
                maxlength={7}
                onInput={(e) => change({ ...draft, theme: { ...theme, [k]: e.currentTarget.value } })}
                {...errors.at(`theme.${k}`)}
              />
              {errors.note(`theme.${k}`)}
            </label>
          ))}
          <label>
            Spacing{' '}
            <Input
              type="range"
              min="0"
              max="96"
              value={theme.spacing}
              onInput={(e) =>
                change({ ...draft, theme: { ...theme, spacing: Number(e.currentTarget.value) } })
              }
            />
            {theme.spacing}px
          </label>
          <article
            class="ap-sample"
            style={{
              color: theme.ink,
              background: theme.paper,
              fontFamily: theme.font === 'serif' ? 'serif' : theme.font === 'mono' ? 'monospace' : 'inherit',
              padding: `${theme.spacing}px`,
            }}
          >
            <strong>Sample heading</strong>
            <p>Your site typography, color, and spacing.</p>
          </article>
          <Button onClick={() => change({ ...draft, theme: null })}>Reset theme</Button>
          <h3>Favicon</h3>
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
          <h3>Webfont</h3>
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
              <h3>Custom head HTML</h3>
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
        <span>{dirty ? 'Unsaved changes' : ready ? 'All changes saved' : 'Loading…'}</span>
        <Button variant="primary" disabled={!writer || !dirty || busy} onClick={save}>
          {busy ? 'Saving…' : 'Save changes'}
        </Button>
      </div>
    </div>
  );
}
