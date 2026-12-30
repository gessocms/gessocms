import { useEffect, useId, useState } from 'preact/hooks';
import { AskAi } from '../../assist/offer';
import { pageName } from '../../pages/pageName';
import { canPlug } from '../../canvas/bound';
import { loadMediaPicker } from '../../media/load';
import { mediaId } from '../../media/id';
import { RichTextField } from '../../richtext/Lazy';
import type { PartNode } from '../../parts/ops';
import type { Node } from '../../state';
import type { AddonNode } from '../../blocks/AddonFields';
import type { OwnNode } from '../../blocks/OwnFields';
import { blockOf } from '../../blocks/registry';
import { Button } from '../../ui/controls';
import { useScreen } from '../../ui/loaded';
import { SelectField } from './fields';
import {
  applyAlt,
  applyDecoration,
  applyEntries,
  applyHref,
  applyLevel,
  applyRich,
  applyText,
  applyWords,
  embedError,
  HEADING_LEVELS,
  isCodeEmbed,
  isHeadingLevel,
  selectedKind,
  startRich,
  wordsOf,
  type HeadingLevel,
} from './content';
import { can as may } from '../../state/role';
import { host } from './host';
import { isPagePath, listPages, pageHref, pagesAt, type PageChoice } from './pages';
import { partSource } from './bind';
import { knownCollections, loadCollections } from './collections';
import { Plug } from './Plug';
import { t } from '../../words';

/** Where a link can lead besides a page. No page has such an id. */
const FILE = 'file';
const ADDRESS = 'address';

type Picker = typeof import('../../media/MediaPicker').MediaPicker;
type Links = typeof import('../../richtext/LinkPicker').LinkPicker;
type ListSettings = typeof import('./ListFields').ListFields;

const RANKS: Record<number, string> = { 1: t('panels.design.ContentFields.rank_1'), 2: t('panels.design.ContentFields.rank_2'), 3: t('panels.design.ContentFields.rank_3') };
const LEVELS = HEADING_LEVELS.map((n) => ({ value: String(n), label: RANKS[n] ? `${n} · ${RANKS[n]}` : String(n) }));

function loadListFields(): Promise<{ ListFields: ListSettings }> {
  const url = './listFields.js';
  return import.meta.env.DEV ? import('./ListFields') : import(/* @vite-ignore */ url);
}

function loadLinks(): Promise<{ LinkPicker: Links }> {
  const url = './linkPicker.js';
  return import.meta.env.DEV ? import('../../richtext/LinkPicker') : import(/* @vite-ignore */ url);
}

function loadPartFields(): Promise<typeof import('../../parts/PartFields')> {
  const url = './partFields.js';
  return import.meta.env.DEV ? import('../../parts/PartFields') : import(/* @vite-ignore */ url);
}

function SharedPart({ node, canEdit }: { node: PartNode; canEdit: boolean }) {
  const { screen, failed } = useScreen(loadPartFields);
  if (screen) return <screen.PartFields node={node} canEdit={canEdit} />;
  return <p class="d-hint" role={failed ? 'alert' : 'status'}>{failed ? t('panels.design.ContentFields.couldnt_load_the_shared_part') : t('panels.design.ContentFields.loading_the_shared_part')}</p>;
}

function loadOwnFields(): Promise<typeof import('../../blocks/OwnFields')> {
  const url = './ownFields.js';
  return import.meta.env.DEV ? import('../../blocks/OwnFields') : import(/* @vite-ignore */ url);
}

const hasOwn = (node: Node): node is Exclude<OwnNode, { kind: 'embed' }> => /^(icon|video|accordion|form|logo|menu|list|table|code|audio|breadcrumbs|contents|search)$/.test(node.kind);

function Own({ node, canEdit }: { node: OwnNode; canEdit: boolean }) {
  const { screen, failed } = useScreen(loadOwnFields);
  if (screen) return <screen.OwnFields node={node} canEdit={canEdit} />;
  return <p class="d-hint" role={failed ? 'alert' : 'status'}>{failed ? t('panels.design.ContentFields.couldnt_load_the_settings_of_2') : t('panels.design.ContentFields.loading_the_settings_of_this_2')}</p>;
}

function loadAddonFields(): Promise<typeof import('../../blocks/AddonFields')> {
  const url = './addonFields.js';
  return import.meta.env.DEV ? import('../../blocks/AddonFields') : import(/* @vite-ignore */ url);
}

function FromAddon({ node, canEdit }: { node: AddonNode; canEdit: boolean }) {
  const { screen, failed } = useScreen(loadAddonFields);
  if (screen) return <screen.AddonFields node={node} canEdit={canEdit} />;
  return <p class="d-hint" role={failed ? 'alert' : 'status'}>{failed ? t('panels.design.ContentFields.couldnt_load_the_settings_of_2') : t('panels.design.ContentFields.loading_the_settings_of_this_2')}</p>;
}

type EntriesNode = Extract<Node, { kind: 'section' | 'container' | 'columns' | 'button-group' | 'gallery' | 'social-links' | 'list' | 'table' | 'tabs' }>;
const hasEntries = (node: Node): node is EntriesNode => !!blockOf(node.kind)?.props.repeats;

/** A box whose entries have a name gets a button for one more of them. */
function Entries({ node, canEdit }: { node: EntriesNode; canEdit: boolean }) {
  const { id, props: { repeats = '' } } = node;
  return (
    <details class="d-sec" open={!!repeats}>
      <summary>{t('panels.design.ContentFields.entries')}</summary>
      <label class="d-row">
        <span>{t('panels.design.ContentFields.one_is_called')}</span>
        <input class="g-input" data-doc-input value={repeats} maxLength={40} disabled={!canEdit} placeholder={t('panels.design.ContentFields.price_person_line')}
          onInput={(e) => applyEntries(id, e.currentTarget.value)} />
      </label>
      <p class="d-note">{repeats ? t('panels.design.ContentFields.people_get_a_button', { word: repeats }) : t('panels.design.ContentFields.with_a_name_people_get')}</p>
    </details>
  );
}

export function ContentFields({ node, canEdit = true }: { node: Node; canEdit?: boolean }) {
  if (hasEntries(node)) return <>{hasOwn(node) && <Own node={node} canEdit={canEdit} />}<Entries node={node} canEdit={canEdit} /></>;
  if (hasOwn(node)) return <Own node={node} canEdit={canEdit} />;
  if (node.kind === 'embed') return <><Own node={node} canEdit={canEdit} /><BlockFields node={node} canEdit={canEdit} /></>;
  if (node.kind === 'addon') return <FromAddon node={node} canEdit={canEdit} />;
  return node.kind === 'part' ? <SharedPart node={node} canEdit={canEdit} /> : <BlockFields node={node} canEdit={canEdit} />;
}

const EXAMPLES = { map: 'https://maps.google.com/…', film: 'https://youtu.be/…', booking: 'https://calendly.com/…' };

function BlockFields({ node, canEdit }: { node: Exclude<Node, PartNode | AddonNode | EntriesNode | Exclude<OwnNode, { kind: 'embed' }>>; canEdit: boolean }) {
  const kind = selectedKind(node);
  const page = host().useDoc((s) => s.page);
  const siteId = page?.siteId;
  const isList = node.kind === 'collection-list';
  const broken = host().useDoc((s) => s.bound?.problems[node.id]);
  const designer = may('design');
  /** Somewhere this block can show an item, or it already does. */
  const can = designer && !!page && canPlug(page, node);
  const [List, setList] = useState<ListSettings | null>(null);
  const [collections, setCollections] = useState(() => knownCollections(siteId));
  const [listError, setListError] = useState('');
  const storedHref =
    node.kind === 'button' || node.kind === 'link' || node.kind === 'embed' ? (node.props.href ?? '') : '';
  const [href, setHref] = useState(storedHref);
  const [typed, setTyped] = useState(false);
  const [hint, setHint] = useState<string | null>(null);
  const [full, setFull] = useState<string | null>(null);
  const problem = hint ?? (node.kind === 'embed' ? embedError(href) : null);
  const problemId = useId();
  /** Null when they are too many for a list. Then only the one that the block leads to is looked up. */
  const [all, setAll] = useState<PageChoice[] | null>();
  const [there, setThere] = useState<{ href: string; pages: PageChoice[] }>();
  const [Links, setLinks] = useState<Links | null>(null);
  const [Picker, setPicker] = useState<Picker | null>(null);
  const openPicker = () => void loadMediaPicker().then((m) => setPicker(() => m.MediaPicker));
  const linked = /^\/media\/([0-9a-f]{64})\./.exec(href)?.[1];
  const [fileName, setFileName] = useState('');
  useEffect(() => {
    setFileName('');
    if (!linked) return;
    const request = new AbortController();
    fetch('/api/editor/media/' + linked, { signal: request.signal })
      .then(async (res) => setFileName(res.ok ? String((await res.json()).name) : res.status === 404 ? t('panels.design.ContentFields.this_file_is_no_longer') : ''))
      .catch(() => {});
    return () => request.abort();
  }, [linked]);

  useEffect(() => {
    setHref(storedHref);
    setHint(null);
  }, [node.id, storedHref]);
  useEffect(() => (setFull(null), setTyped(false)), [node.id]);

  useEffect(() => {
    if (!siteId || (kind !== 'link' && kind !== 'button')) {
      setAll(undefined);
      return;
    }
    let live = true;
    listPages(siteId)
      .then((list) => {
        if (live) setAll(list);
      })
      .catch(() => {
        // Without the list a page can still be searched for, where it can be tried again.
        if (live) setAll(null);
      });
    return () => {
      live = false;
    };
  }, [siteId, kind]);

  useEffect(() => {
    // Whoever types an address keeps the field for it, so nothing is asked for each letter.
    if (!siteId || all !== null || typed || !isPagePath(storedHref)) return;
    let live = true;
    pagesAt(siteId, storedHref).then(
      (pages) => live && setThere({ href: storedHref, pages }),
      // The address stays in the place of the name.
      () => {},
    );
    return () => {
      live = false;
    };
  }, [siteId, all, typed, storedHref]);

  useEffect(() => {
    if (!isList || !designer) return;
    loadListFields().then((m) => setList(() => m.ListFields), () => setListError(t('panels.design.ContentFields.couldnt_load_the_settings_of')));
  }, [isList]);

  useEffect(() => {
    if (!siteId || !(isList || can)) return;
    let live = true;
    setListError('');
    loadCollections(siteId).then(
      (all) => live && setCollections(all),
      () => live && setListError(t('panels.design.ContentFields.couldnt_load_collections_select_this')),
    );
    return () => {
      live = false;
    };
  }, [siteId, isList || can, node.id]);

  const id = node.id;
  const commitHref = (value: string) => setHint(applyHref(id, value));
  const showsText = !!partSource(node, 'text');
  const showText = !showsText && (node.kind === 'text' || node.kind === 'heading' || node.kind === 'link');
  const rich = showText && node.kind === 'text' && node.props.rich === true;
  const formatted = showText && node.kind === 'heading' && node.props.rich ? node : null;
  const showLabel = !showsText && node.kind === 'button';
  const leads = node.kind === 'link' || node.kind === 'button';
  const hasHref = leads || node.kind === 'embed';
  const looked = there?.href === href;
  const pages = all ?? (looked ? there.pages : []);
  const current = pages.find((p) => pageHref(p.slug) === href);
  // Until its name is here, a page goes by its address.
  const way = typed ? ADDRESS : (current?.id ?? (linked ? FILE : !all && !looked && isPagePath(href) ? href : href ? ADDRESS : ''));
  if (!kind && node.kind !== 'text' && !isList) return null;
  const plug = { node, collections, canEdit: canEdit && designer, can };

  return (
    <details class="d-sec" open>
      <summary>{t('panels.design.ContentFields.content')}</summary>
      {listError && <p class="d-hint" role="alert">{listError}</p>}
      {broken && <p class="d-hint" role="status">{broken}</p>}
      {isList && !designer && <p class="d-note">{t('panels.design.ContentFields.what_this_list_shows_is')}</p>}
      {isList && designer && page && (List ? <List key={id} node={node} page={page} collections={collections} canEdit={canEdit} /> : !listError && <p class="d-note">{t('panels.design.ContentFields.loading_the_settings_of_this')}</p>)}
      {(showsText || showText || showLabel) && (
        <Plug {...plug} part="text">
          {rich && (
            <RichTextField key={id} label={t('panels.design.ContentFields.text')} value={node.props.text} bare disabled={!canEdit} error={full} onUndo={(redo) => (redo ? host().store.redo() : host().store.undo())}
              onChange={(html) => setFull(applyRich(id, html))} />
          )}
          {showText && !rich && (
            <label class="d-row">
              <span>{t('panels.design.ContentFields.text')}</span>
              <textarea
                class="g-input"
                data-doc-input
                aria-label={t('panels.design.ContentFields.text')}
                rows={3}
                value={formatted ? wordsOf(formatted.props.text) : (node.props.text ?? '')}
                disabled={!canEdit}
                aria-describedby={formatted ? `${problemId}-format` : undefined}
                onInput={(e) => (formatted ? applyWords(formatted, e.currentTarget.value) : applyText(id, 'text', e.currentTarget.value))}
              />
            </label>
          )}
          {formatted && canEdit && <p class="d-note" id={`${problemId}-format`}>{t('panels.design.ContentFields.this_heading_has_formatting_typing')}</p>}
          {showLabel && (
            <label class="d-row">
              <span>{t('panels.design.ContentFields.label')}</span>
              <input
                class="g-input"
                data-doc-input
                aria-label={t('panels.design.ContentFields.button_label')}
                value={node.props.label ?? ''}
                disabled={!canEdit}
                onInput={(e) => applyText(id, 'label', e.currentTarget.value)}
              />
            </label>
          )}
        </Plug>
      )}
      {showText && !rich && node.kind === 'text' && canEdit && (
        <button type="button" class="d-link d-go" onClick={() => startRich(node)}>{t('panels.design.ContentFields.add_formatting')}</button>
      )}
      {designer && node.kind === 'heading' && isHeadingLevel(node.props.level) && (
        <SelectField
          label={t('panels.design.ContentFields.level')}
          value={String(node.props.level)}
          options={LEVELS}
          disabled={!canEdit}
          onChange={(v) => {
            const n = Number(v);
            if (isHeadingLevel(n)) applyLevel(id, n as HeadingLevel);
          }}
        />
      )}
      {node.kind === 'image' && (
        <>
          <Plug {...plug} part="image">
            <label class="d-row">
              <span>{t('panels.design.ContentFields.image')}</span>
              <Button
                disabled={!canEdit}
                aria-label={node.props.src ? t('panels.design.ContentFields.replace_image') : t('panels.design.ContentFields.choose_image')}
                onClick={() => host().act?.({ what: 'picture', id })}
              >
                {node.props.src ? t('panels.design.ContentFields.replace') : t('panels.design.ContentFields.choose')}
              </Button>
            </label>
          </Plug>
          <Plug {...plug} part="alt">
            <label class="d-row">
              <span>{t('panels.design.ContentFields.alt')}</span>
              <textarea
                class="g-input"
                data-doc-input
                rows={2}
                aria-label={t('panels.design.ContentFields.alt_text')}
                value={node.props.alt ?? ''}
                placeholder={partSource(node, 'image') ? t('panels.design.ContentFields.from_the_media_library') : undefined}
                maxLength={300}
                disabled={!canEdit || !!node.props.decorative || !!partSource(node, 'image')}
                onInput={(e) => applyAlt(id, e.currentTarget.value)}
              />
            </label>
            {canEdit && !node.props.decorative && !partSource(node, 'image') && mediaId(node.props.src) && (
              <AskAi want={() => ({ what: 'picture', media: mediaId(node.props.src)! })} done={(alt) => applyAlt(id, alt)}>{t('assist.offer.describe')}</AskAi>
            )}
            {!partSource(node, 'image') && (
              <label class="d-check">
                <input type="checkbox" checked={!!node.props.decorative} disabled={!canEdit} onChange={(e) => applyDecoration(id, e.currentTarget.checked)} />
                {t('panels.design.ContentFields.only_decoration')}
              </label>
            )}
          </Plug>
        </>
      )}
      {node.kind === 'heading' && <Plug {...plug} part="href">
        {/* Words of a heading get their links while they are written. This one is of the whole heading. */}
        {plug.can && <span class="d-row"><span>{t('panels.design.ContentFields.link')}</span><span class="d-none">{t('panels.design.ContentFields.none')}</span></span>}
      </Plug>}
      {hasHref && (
        <Plug {...plug} part="href">
          {leads && (
            <SelectField
              label={t('panels.design.ContentFields.leads_to')}
              value={way}
              empty={t('panels.design.ContentFields.choose_or_type')}
              options={[
                ...(all ?? (current ? [current] : [])).map((p) => ({ value: p.id, label: pageName(p, pages, (each) => each.title) })),
                { value: FILE, label: t('panels.design.ContentFields.a_file') },
                { value: ADDRESS, label: t('panels.design.ContentFields.another_address') },
              ]}
              disabled={!canEdit}
              onChange={(v) => {
                setTyped(v === ADDRESS);
                if (v === FILE) return openPicker();
                const page = pages.find((p) => p.id === v);
                if (!page) return;
                const next = pageHref(page.slug);
                setHref(next);
                commitHref(next);
              }}
            />
          )}
          {/* A button, since the arrow keys change a closed select in some browsers, and would open the search. */}
          {leads && all === null && canEdit && (
            <button type="button" class="d-link d-go" onClick={() => loadLinks().then((m) => setLinks(() => m.LinkPicker), () => setHint(t('pages.Goal.the_list_of_pages_could')))}>
              {t('panels.design.ContentFields.find_a_page')}
            </button>
          )}
          {(!leads || !way || way === ADDRESS) && !(node.kind === 'embed' && isCodeEmbed(node.props.href)) && (
            <label class="d-row">
              <span>{t('panels.design.ContentFields.address')}</span>
              <input
                class="g-input"
                data-doc-input
                aria-label={t('panels.design.ContentFields.address')}
                placeholder={node.kind === 'embed' ? (node.props.shows ? EXAMPLES[node.props.shows] : t('panels.design.ContentFields.youtube_vimeo_maps_or_calendly')) : undefined}
                aria-invalid={problem ? true : undefined}
                aria-describedby={problem ? problemId : undefined}
                value={href}
                maxLength={2048}
                disabled={!canEdit}
                onInput={(e) => {
                  const v = e.currentTarget.value;
                  // Half an address can be the one of a page. The field stays while somebody writes.
                  setTyped(true);
                  setHref(v);
                  if (v.trim()) commitHref(v);
                  else setHint(null);
                }}
                onChange={(e) => commitHref(e.currentTarget.value)}
                onBlur={(e) => commitHref(e.currentTarget.value)}
              />
            </label>
          )}
          {way === FILE && (
            <div class="d-row">
              <span>{t('panels.design.ContentFields.file')}</span>
              <Button disabled={!canEdit} aria-label={t('panels.design.ContentFields.link_to_another_file')} onClick={openPicker}>{t('panels.design.ContentFields.replace')}</Button>
            </div>
          )}
          {fileName && <p class="d-hint">{fileName}</p>}
          {problem && (
            <p class="d-hint" role="alert" id={problemId}>
              {problem}
            </p>
          )}
        </Plug>
      )}
      {node.kind === 'embed' && (showsText || can) && (
        <Plug {...plug} part="text">
          <label class="d-row">
            <span>{t('panels.design.ContentFields.title')}</span>
            <input class="g-input" data-doc-input aria-label={t('panels.design.ContentFields.embed_title')} value={node.props.text ?? ''} disabled={!canEdit}
              onInput={(e) => applyText(id, 'text', e.currentTarget.value)} />
          </label>
        </Plug>
      )}
      {Picker && (
        <Picker
          onChoose={(file) => {
            setHref(file.src);
            commitHref(file.src);
            setPicker(null);
          }}
          onClose={() => setPicker(null)}
        />
      )}
      {Links && (
        <Links
          onPick={({ href }) => {
            setTyped(false);
            setHref(href);
            commitHref(href);
            setLinks(null);
          }}
          onClose={() => setLinks(null)}
        />
      )}
    </details>
  );
}
