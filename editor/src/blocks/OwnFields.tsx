import type { ComponentChildren } from 'preact';
import { useEffect, useId, useState } from 'preact/hooks';
import { request } from '../api/request';
import type { MediaItem } from '../media/api';
import { loadMediaPicker } from '../media/load';
import { embedOf } from '../canvas/embed';
import { hrefError, isCodeEmbed } from '../panels/design/content';
import { host } from '../panels/design/host';
import { can } from '../state/role';
import { newNodeId } from '../layers/basics';
import type { Node, Op } from '../state/types';
import { LoadError, useLoaded, useScreen } from '../ui/loaded';
import './blocks.css';
import { t } from '../words';

/** The blocks with settings of their own. The others share the fields of ContentFields. */
export type OwnNode = Extract<Node, { kind: 'icon' | 'video' | 'accordion' | 'form' | 'logo' | 'menu' | 'embed' | 'list' | 'table' | 'code' | 'audio' | 'breadcrumbs' | 'contents' | 'search' }>;

type Picker = typeof import('../media/MediaPicker').MediaPicker;
type FormRow = { id: string; title: string; active: boolean };

function loadIcons(): Promise<typeof import('./IconPicker')> {
  const url = './iconPicker.js';
  return import.meta.env.DEV ? import('./IconPicker') : import(/* @vite-ignore */ url);
}

/** One undoable write. Nothing in it takes the property away. */
function set(id: string, prop: Extract<Op, { op: 'set' }>['prop'], value: unknown): void {
  host().store.apply([value === undefined || value === '' ? { op: 'unset', id, prop } : ({ op: 'set', id, prop, value } as Op)]);
}

function Words({ node, label, note, area, rows = 2 }: { node: OwnNode & { props: { text?: string } }; label: string; note?: string; area?: boolean; rows?: number }) {
  const id = useId();
  const shared = {
    class: 'g-input',
    'data-doc-input': true,
    value: node.props.text ?? '',
    'aria-describedby': note ? id : undefined,
    // The line of a text that folds out may be empty, but it is there.
    onInput: (e: { currentTarget: { value: string } }) => (area ? host().store.apply([{ op: 'set', id: node.id, prop: 'text', value: e.currentTarget.value }]) : set(node.id, 'text', e.currentTarget.value)),
  };
  return (
    <>
      <label class="d-row">
        <span>{label}</span>
        {area ? <textarea rows={rows} {...shared} class={rows > 2 ? 'g-input own-code' : 'g-input'} spellcheck={rows > 2 ? false : undefined} /> : <input maxLength={300} {...shared} />}
      </label>
      {note && <p class="d-note" id={id}>{note}</p>}
    </>
  );
}

function Address({ node }: { node: Extract<OwnNode, { kind: 'icon' }> }) {
  const stored = node.props.href ?? '';
  const [typed, type] = useState(stored);
  useEffect(() => type(stored), [node.id, stored]);
  const id = useId();
  const problem = typed.trim() ? hrefError(typed) : null;
  return (
    <>
      <label class="d-row">
        <span>{t('blocks.OwnFields.leads_to')}</span>
        <input class="g-input" data-doc-input inputMode="url" maxLength={2048} value={typed} aria-invalid={problem ? true : undefined} aria-describedby={problem ? id : undefined}
          onInput={(e) => {
            const value = e.currentTarget.value;
            type(value);
            if (!value.trim() || !hrefError(value)) set(node.id, 'href', value.trim());
          }} />
      </label>
      {problem && <p class="d-hint" role="alert" id={id}>{problem}</p>}
    </>
  );
}

/** A file of the library, and the way to another one or to none. */
function File({ node, prop, label, kind, children }: { node: OwnNode; prop: 'src' | 'poster'; label: string; kind: 'image' | 'video' | 'audio'; children?: ComponentChildren }) {
  const src = (node.props as { src?: string; poster?: string })[prop];
  const [Library, open] = useState<Picker | null>(null);
  const [failed, fail] = useState(false);
  const name = label.toLowerCase();
  return (
    <>
      <div class="d-row">
        <span>{label}</span>
        <span class="own-file">
          <button type="button" class="d-link" aria-label={src ? t('blocks.OwnFields.change', { name }) : t('blocks.OwnFields.choose', { name })}
            onClick={() => loadMediaPicker().then((m) => (fail(false), open(() => m.MediaPicker)), () => fail(true))}>{src ? t('blocks.OwnFields.change_2') : t('blocks.OwnFields.choose_2')}</button>
          {src && <button type="button" class="d-link" aria-label={t('blocks.OwnFields.remove', { name })} onClick={() => set(node.id, prop, undefined)}>{t('blocks.OwnFields.remove_2')}</button>}
        </span>
      </div>
      {children}
      {failed && <p class="d-hint" role="alert">{t('blocks.OwnFields.couldnt_open_the_library_try')}</p>}
      {Library && <Library kind={kind} onClose={() => open(null)} onChoose={(file: MediaItem) => {
        set(node.id, prop, file.src);
        open(null);
      }} />}
    </>
  );
}

function Check({ node, prop, label }: { node: OwnNode; prop: 'open' | 'stacked' | 'head' | 'side' | 'ask' | 'here'; label: string }) {
  return (
    <label class="own-check">
      <input type="checkbox" checked={(node.props as Record<string, unknown>)[prop] === true} onChange={(e) => set(node.id, prop, e.currentTarget.checked || undefined)} />
      {label}
    </label>
  );
}

function Icon({ node }: { node: Extract<OwnNode, { kind: 'icon' }> }) {
  const { screen, failed } = useScreen(loadIcons);
  return (
    <>
      {screen ? <screen.IconPicker value={node.props.icon} disabled={false} onPick={(icon) => set(node.id, 'icon', icon)} />
        : <p class="d-note" role={failed ? 'alert' : 'status'}>{failed ? t('blocks.OwnFields.couldnt_load_the_icons_open') : t('blocks.OwnFields.loading_the_icons')}</p>}
      <Address node={node} />
      <Words node={node} label={t('blocks.OwnFields.meaning')} note={t('blocks.OwnFields.read_out_to_people_who')} />
    </>
  );
}

/** The place that a map shows, or null when `href` is no map of a place. */
export function placeOf(href: string): string | null {
  if (!href) return '';
  const url = URL.parse(href);
  return url?.hostname === 'maps.google.com' ? url.searchParams.get('q') : null;
}

/** The address of a map. `words` is a place, or a link that somebody copied from Google Maps. */
export function mapOf(words: string): string {
  const url = /^https:\/\/(www\.|maps\.)*google\./.test(words) ? URL.parse(words) : null;
  const inPath = /\/maps\/(?:place|search)\/([^/@]+)/.exec(url?.pathname ?? '')?.[1];
  let place = url?.searchParams.get('q') ?? url?.searchParams.get('query') ?? inPath?.replace(/\+/g, ' ') ?? words;
  if (inPath && place !== words) place = decodeURIComponent(place);
  return `https://maps.google.com/maps?${new URLSearchParams({ q: place.trim(), output: 'embed' })}`;
}

/** One of a few things. The first stands for nothing chosen. */
function Choose({ node, prop, label, options }: { node: OwnNode; prop: 'marks' | 'depth'; label: string; options: [value: string | number, label: string][] }) {
  const value = (node.props as Record<string, unknown>)[prop] ?? options[0][0];
  return (
    <label class="d-row">
      <span>{label}</span>
      <select class="g-select" data-doc-input value={String(value)} onChange={(e) => set(node.id, prop, options.find(([each]) => String(each) === e.currentTarget.value)?.[0])}>
        {options.map(([each, name]) => <option key={each} value={String(each)}>{name}</option>)}
      </select>
    </label>
  );
}

/** Every row gets or loses its last cell, as one step to undo. A row that was shorter has as many as the others then. */
function Columns({ node }: { node: Extract<OwnNode, { kind: 'table' }> }) {
  const rows = node.children.filter((row) => row.kind === 'container');
  const most = Math.max(0, ...rows.map((row) => row.children.length));
  const add = () => rows.flatMap((row) => Array.from({ length: most + 1 - row.children.length }, (_, i): Op => ({ op: 'insert', parent: row.id, index: row.children.length + i, node: { id: newNodeId(), kind: 'text', props: { text: '' }, children: [] } })));
  const remove = () => rows.filter((row) => row.children.length === most).map((row): Op => ({ op: 'remove', id: row.children[most - 1].id }));
  return (
    <div class="d-row">
      <span>{t('blocks.OwnFields.columns')}</span>
      <span class="own-file">
        <button type="button" class="d-link" onClick={() => host().store.apply(add())}>{t('blocks.OwnFields.add_a_column')}</button>
        {most > 1 && <button type="button" class="d-link" onClick={() => host().store.apply(remove())}>{t('blocks.OwnFields.remove_the_last_column')}</button>}
      </span>
    </div>
  );
}

function Place({ node }: { node: Extract<OwnNode, { kind: 'embed' }> }) {
  const place = placeOf(node.props.href ?? '');
  const [typed, type] = useState(place ?? '');
  useEffect(() => type(place ?? ''), [node.id, place]);
  const id = useId();
  if (place === null || (!place && node.props.shows && node.props.shows !== 'map')) return null;
  const wrong = !!typed.trim() && !embedOf(mapOf(typed));
  return (
    <details class="d-sec" open>
      <summary>{t('blocks.OwnFields.map')}</summary>
      <label class="d-row">
        <span>{t('blocks.OwnFields.place')}</span>
        <input class="g-input" data-doc-input maxLength={2048} value={typed} aria-invalid={wrong || undefined} aria-describedby={id}
          onInput={(e) => type(e.currentTarget.value)}
          onChange={(e) => {
            const value = e.currentTarget.value.trim();
            if (!value) set(node.id, 'href', undefined);
            else if (embedOf(mapOf(value))) set(node.id, 'href', mapOf(value));
          }} />
      </label>
      <p class={wrong ? 'd-hint' : 'd-note'} role={wrong ? 'alert' : undefined} id={id}>
        {wrong ? t('blocks.OwnFields.write_only_the_street_and') : t('blocks.OwnFields.street_and_town_as_you')}
      </p>
    </details>
  );
}

/** What an owner let in from another service, by its name. Nothing is offered where nothing was let in. */
function Outside({ node }: { node: Extract<OwnNode, { kind: 'embed' }> }) {
  const site = host().useDoc((s) => s.page?.siteId) ?? '';
  const code = useLoaded((signal) => request<{ on: boolean; embeds: { id: string; name: string }[] }>(`/sites/${encodeURIComponent(site)}/code`, { signal }), [site]);
  const { href, text } = node.props;
  const placed = isCodeEmbed(href);
  const { on, embeds } = code.value ?? { on: false, embeds: [] };
  if (code.error && placed) return <LoadError retry={code.reload}>{t('blocks.OwnFields.could_not_load_the_code')}</LoadError>;
  if (!code.value || (!placed && !(on && embeds.length))) return null;
  const known = embeds.find((one) => `code:${one.id}` === href);
  const place = (next: string) => {
    const one = embeds.find((each) => `code:${each.id}` === next);
    // Its name is the title that visitors hear, until somebody writes another.
    const named = text && text !== known?.name;
    host().store.apply([
      one ? { op: 'set', id: node.id, prop: 'href', value: next } : { op: 'unset', id: node.id, prop: 'href' },
      ...(named ? [] : [one ? { op: 'set', id: node.id, prop: 'text', value: one.name } : { op: 'unset', id: node.id, prop: 'text' }]),
    ] as Op[]);
  };
  return (
    <>
      <label class="d-row">
        <span>{t('blocks.OwnFields.another_service')}</span>
        <select class="g-select" data-doc-input value={placed ? href : ''} onChange={(e) => place(e.currentTarget.value)}>
          <option value="">{t('blocks.OwnFields.none')}</option>
          {placed && !known && <option value={href}>{t('blocks.OwnFields.one_that_was_removed')}</option>}
          {embeds.map((one) => <option key={one.id} value={`code:${one.id}`}>{one.name}</option>)}
        </select>
      </label>
      {placed && !(on && known) && <p class="d-note">{t('blocks.OwnFields.visitors_do_not_see_this')}</p>}
    </>
  );
}

/** What another site shows can wait until a visitor wants it. */
function Ask({ node }: { node: Extract<OwnNode, { kind: 'embed' }> }) {
  return (
    <>
      <Check node={node} prop="ask" label={t('blocks.OwnFields.load_it_only_after_a')} />
      <p class="d-note">{t('blocks.OwnFields.until_then_the_other_site')}</p>
    </>
  );
}

function Form({ node }: { node: Extract<OwnNode, { kind: 'form' }> }) {
  const site = host().useDoc((s) => s.page?.siteId) ?? '';
  const forms = useLoaded((signal) => request<{ forms: FormRow[] }>(`/sites/${encodeURIComponent(site)}/forms`, { signal }).then((r) => r.forms), [site]);
  const chosen = node.props.form ?? '';
  const all = forms.value;
  const form = all?.find((each) => each.id === chosen);
  if (forms.error) return <LoadError retry={forms.reload}>{t('blocks.OwnFields.couldnt_load_your_forms')}</LoadError>;
  if (!all) return <p class="d-note" role="status">{t('blocks.OwnFields.loading_your_forms')}</p>;
  return (
    <>
      {all.length > 0 && (
        <label class="d-row">
          <span>{t('blocks.OwnFields.form')}</span>
          <select class="g-select" data-doc-input value={chosen} onChange={(e) => set(node.id, 'form', e.currentTarget.value)}>
            <option value="">{t('blocks.OwnFields.choose_a_form')}</option>
            {chosen && !form && <option value={chosen}>{t('blocks.OwnFields.a_form_that_was_deleted')}</option>}
            {all.map((each) => <option key={each.id} value={each.id}>{each.title}</option>)}
          </select>
        </label>
      )}
      {!all.length && <p class="d-note">{t('blocks.OwnFields.you_have_no_forms_yet')}</p>}
      {form && !form.active && <p class="d-note">{t('blocks.OwnFields.this_form_is_closed_visitors')}</p>}
      {can('publish') && <p class="d-note"><a href="?tab=Forms">{all.length ? t('blocks.OwnFields.open_your_forms') : t('blocks.OwnFields.make_a_form')}</a></p>}
    </>
  );
}

/** What somebody can say about such a block. Loaded on demand as `assets/ownFields.js`. */
export function OwnFields({ node, canEdit }: { node: OwnNode; canEdit: boolean }) {
  if (node.kind === 'embed') return <fieldset class="own-fields" disabled={!canEdit}><Place key={node.id} node={node} />{can('design') && <Outside node={node} />}{can('design') && node.props.href && <Ask node={node} />}</fieldset>;
  return (
    <details class="d-sec" open>
      <summary>{t('blocks.OwnFields.content')}</summary>
      <fieldset class="own-fields" disabled={!canEdit}>
        {node.kind === 'icon' && <Icon key={node.id} node={node} />}
        {node.kind === 'video' && (
          <>
            <File node={node} prop="src" label={t('blocks.OwnFields.video')} kind="video" />
            <File node={node} prop="poster" label={t('blocks.OwnFields.picture_before_it_plays')} kind="image" />
            <Words node={node} label={t('blocks.OwnFields.what_it_shows')} note={t('blocks.OwnFields.read_out_to_people_who_2')} />
          </>
        )}
        {node.kind === 'accordion' && (
          <>
            <Words node={node} label={t('blocks.OwnFields.words')} area />
            <Check node={node} prop="open" label={t('blocks.OwnFields.open_from_the_start')} />
          </>
        )}
        {node.kind === 'form' && <Form node={node} />}
        {node.kind === 'list' && (can('design')
          ? <Choose node={node} prop="marks" label={t('blocks.OwnFields.in_front_of_each_line')} options={[['points', t('blocks.OwnFields.points')], ['numbers', t('blocks.OwnFields.numbers')], ['ticks', t('blocks.OwnFields.ticks')], ['none', t('blocks.OwnFields.nothing')]]} />
          : <p class="d-note">{t('blocks.OwnFields.select_a_line_on_the')}</p>)}
        {node.kind === 'table' && (
          <>
            <Words node={node} label={t('blocks.OwnFields.title_of_the_table')} />
            {can('design') && (
              <>
                <Check node={node} prop="head" label={t('blocks.OwnFields.first_row_is_a_heading')} />
                <Check node={node} prop="side" label={t('blocks.OwnFields.first_column_is_a_heading')} />
                <Columns node={node} />
              </>
            )}
          </>
        )}
        {node.kind === 'code' && <Words node={node} label={t('blocks.OwnFields.lines')} area rows={8} />}
        {node.kind === 'audio' && (
          <>
            <File node={node} prop="src" label={t('blocks.OwnFields.recording')} kind="audio" />
            <Words node={node} label={t('blocks.OwnFields.title')} note={t('blocks.OwnFields.visitors_read_it_above_the')} />
          </>
        )}
        {node.kind === 'breadcrumbs' && <p class="d-note">{t('blocks.OwnFields.visitors_see_the_pages_above')}</p>}
        {node.kind === 'contents' && (
          <>
            {can('design') && <Choose node={node} prop="depth" label={t('blocks.OwnFields.down_to_heading')} options={[[3, t('blocks.OwnFields.level_3')], [2, t('blocks.OwnFields.level_2')], [4, t('blocks.OwnFields.level_4')]]} />}
            {can('design') && <Check node={node} prop="here" label={t('blocks.OwnFields.only_what_stands_in_its_section')} />}
            <p class="d-note">{t('blocks.OwnFields.it_lists_the_headings_of')}</p>
          </>
        )}
        {node.kind === 'search' && <p class="d-note">{t('blocks.OwnFields.visitors_find_the_pages_that')}</p>}
        {node.kind === 'logo' && (
          <File node={node} prop="src" label={t('blocks.OwnFields.picture')} kind="image">
            <p class="d-note">{t('blocks.OwnFields.without_a_picture_visitors_read')}</p>
          </File>
        )}
        {node.kind === 'menu' && (
          <>
            <Check node={node} prop="stacked" label={t('blocks.OwnFields.links_below_each_other')} />
            {can('publish') && <p class="d-note"><a href="?tab=Navigation">{t('blocks.OwnFields.change_the_menu')}</a></p>}
          </>
        )}
      </fieldset>
    </details>
  );
}
