import type { ComponentChildren, ComponentType } from 'preact';
import { useState } from 'preact/hooks';
import type { Node } from '../../state';
import { anchorOf, type Anchor } from './anchor';
import './bind.css';
import { describeSource, formatsFor, nameSource, PART_NAMES, partSource, setFormat, shownAt, unbindPart, type Part } from './bind';
import type { Collection } from './collections';
import { SelectField } from './fields';
import { host } from './host';
import { t } from '../../words';

type Menu = typeof import('./BindMenu').BindMenu;

export function loadMenu(): Promise<{ BindMenu: Menu }> {
  const url = './bind.js';
  return import.meta.env.DEV ? import('./BindMenu') : import(/* @vite-ignore */ url);
}

export const PlugIcon = () => (
  <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true">
    <path d="M6 1v4M10 1v4M3 5h10v2a5 5 0 0 1-10 0zM8 12v3" />
  </svg>
);

/**
 * One part of a block: its own value, with a button to show a field instead, or the field it shows.
 * `children` are the controls for its own value.
 */
export function Plug({ node, part, collections, canEdit, can, children }: {
  node: Node; part: Part; collections: Collection[] | null; canEdit: boolean;
  /** The block is somewhere with an item to show. */
  can: boolean;
  children?: ComponentChildren;
}) {
  const [menu, setMenu] = useState<{ View: ComponentType<Parameters<Menu>[0]>; anchor: Anchor } | null>(null);
  const [failed, fail] = useState(false);
  const { store, useDoc } = host();
  const bound = useDoc((s) => s.bound);
  const root = useDoc((s) => s.page?.root);
  const source = partSource(node, part);
  const name = PART_NAMES[part];
  const from = collections?.find((c) => c.slug === node.binding?.collection);
  const open = (e: MouseEvent) => {
    const anchor = anchorOf(e.currentTarget as Element);
    fail(false);
    loadMenu().then((m) => setMenu({ View: m.BindMenu, anchor }), () => fail(true));
  };
  const shown = root && source ? shownAt(bound, root, node.id) : undefined;
  const label = source ? nameSource(source, from, collections ?? []) : '';
  const type = source ? describeSource(source, from, collections ?? [])?.type : undefined;
  const formats = part === 'text' ? formatsFor(type) : [];
  return (
    <>
      {source ? (
        <div class="d-row">
          <span>{name}</span>
          <div class="d-bound">
            <button type="button" class="d-chip" disabled={!canEdit} aria-haspopup="dialog" aria-label={t('panels.design.Plug.shows_change', { name, label })} title={label} onClick={open}>
              <PlugIcon /><span>{label}</span>
            </button>
            <button
              type="button" class="d-unplug" disabled={!canEdit} aria-label={t('panels.design.Plug.disconnect', { name: name.toLowerCase() })} title={t('panels.design.Plug.disconnect_and_keep_what_it')}
              onClick={() => root && store.apply(unbindPart(node, part, shown))}
            >×</button>
          </div>
        </div>
      ) : can && canEdit ? (
        <div class="d-plugged">
          <div>{children}</div>
          <button type="button" class="d-plug" aria-haspopup="dialog" aria-label={t('panels.design.Plug.show_a_field_as_the', { name: name.toLowerCase() })} title={t('panels.design.Plug.show_a_field')} onClick={open}><PlugIcon /></button>
        </div>
      ) : children}
      {source && formats.length > 0 && (
        <SelectField label={t('panels.design.Plug.format')} empty={t('panels.design.Plug.as_stored')} value={(node.props as { format?: string }).format ?? ''} options={formats} disabled={!canEdit} onChange={(v) => store.apply(setFormat(node, v))} />
      )}
      {failed && <p class="d-hint" role="alert">{t('panels.design.Plug.couldnt_open_the_fields_try')}</p>}
      {menu && <menu.View id={node.id} part={part} anchor={menu.anchor} close={() => setMenu(null)} />}
    </>
  );
}
