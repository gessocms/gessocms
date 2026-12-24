import type { VNode } from 'preact';
import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import { host } from '../panels/design/host';
import type { Node } from '../state';
import type { Parts } from '../parts/parts';
import { blockName, type BlockKind } from '../blocks/registry';
import { AddSection } from '../sections/AddSection';
import { mayRemove, placeOf, repeats } from './acts';
import { extraText, nodeLabel } from './label';
import { can } from '../state/role';
import { SIGNS, written } from './written';
import { t } from '../words';

/** A block somebody can edit. A list holds those that every one of its items shows. */
interface Entry {
  node: Node;
  inside: Entry[];
}

export function entries(node: Node): Entry[] {
  const inside = node.children.flatMap(entries);
  if (node.kind === 'collection-list') return [{ node, inside }];
  if (node.kind === 'part') return [{ node, inside: [] }];
  return written(node.kind) ? [{ node, inside: [] }, ...inside] : inside;
}

const everyNode = (list: Entry[]): Node[] => list.flatMap(({ node, inside }) => [node, ...everyNode(inside)]);

/** What stands for a block in the list: its words, or the field it shows. */
export function told(node: Node, label: string): string {
  const text = extraText(node) || label;
  const field = node.kind === 'collection-list' ? text : /^\{(.+)\}$/.exec(text)?.[1];
  return field ? field[0].toUpperCase() + field.slice(1) : text;
}

/** One part of the page, as wide as the window, with what can be written in it. */
export interface Part {
  node: Node;
  title: string;
  about: string;
  list: Entry[];
}

function find(node: Node, is: (node: Node) => boolean): Node | undefined {
  if (is(node)) return node;
  for (const child of node.children) {
    const found = find(child, is);
    if (found) return found;
  }
}

/** The page from top to bottom, by its sections. A section is known by its first heading, or by what is in it. */
export function partsOfPage(root: Node, parts?: Parts): Part[] {
  return root.children.map((node) => {
    const list = entries(node);
    if (node.kind === 'part') return { node, title: nodeLabel(node, parts), about: blockName('part'), list };
    // The words in a list come from its items and do not name the section.
    const nodes = list.map((entry) => entry.node);
    const heading = nodes.find((each) => each.kind === 'heading' && extraText(each));
    const other = nodes.find((each) => each !== heading && extraText(each));
    const box = find(node, (each) => !!repeats(each));
    const set = box && !['container', 'columns'].includes(box.kind) ? box : undefined;
    const named = set ?? (other ? undefined : nodes[0]);
    const title = heading ? told(heading, '') : named ? blockName(named.kind) : other ? told(other, '') : blockName(node.kind);
    const about = box ? `${box.children.length} × ${repeats(box)}` : heading && other ? told(other, '') : nodes[0] ? blockName(nodes[0].kind) : t('layers.QuickEdit.only_decoration');
    return { node, title, about: about === title ? blockName(node.kind) : about, list };
  });
}

type Fields = typeof import('../panels/design/ContentFields').ContentFields;
type Props = { root: Node; selection: string | null; writer: boolean };

export function QuickEdit({ root, selection, writer }: Props) {
  const h = host();
  const { store, useDoc } = h;
  const parts = useDoc((s) => s.parts);
  const site = useDoc((s) => s.page?.siteId);
  const [Fields, setFields] = useState<Fields | null>(null);
  const active = useRef<HTMLDivElement>(null);
  const page = useMemo(() => partsOfPage(root, parts), [root, parts]);
  const inUse = page.find(({ node }) => node.id === selection || (!!selection && !!placeOf(node, selection)))?.node.id;
  /** The section whose blocks are listed: the one in use, or one that was opened here. */
  const [open, setOpen] = useState<string | null>(null);
  useEffect(() => {
    if (inUse) setOpen(inUse);
  }, [inUse, selection]);
  const only = page.length === 1 ? page[0].node.id : null;

  useEffect(() => {
    const url = './contentFields.js';
    void (import.meta.env.DEV ? import('../panels/design/ContentFields') : import(/* @vite-ignore */ url)).then((m) =>
      setFields(() => m.ContentFields),
    );
  }, []);

  useEffect(() => {
    const item = active.current;
    if (!item) return;
    // Its fields load after it opens. Later it grows as somebody types, and must stay where it is.
    const watch = new ResizeObserver(() => {
      const writing = item.contains(document.activeElement?.closest('fieldset') ?? null);
      if (!writing) item.scrollIntoView({ block: 'nearest' });
    });
    watch.observe(item);
    return () => watch.disconnect();
  }, [selection, open]);

  const order = (node: Node) => {
    const at = placeOf(root, node.id);
    if (!at || !writer) return null;
    const last = at.parent.children.length - 1;
    return (
      <div class="quick-order">
        <button type="button" disabled={!at.index} onClick={() => h.act?.({ what: 'up', id: node.id })}>{t('layers.QuickEdit.move_up')}</button>
        <button type="button" disabled={at.index === last} onClick={() => h.act?.({ what: 'down', id: node.id })}>{t('layers.QuickEdit.move_down')}</button>
        {mayRemove(at, can('design')) && (
          <button type="button" class="is-away" onClick={() => h.act?.({ what: 'remove', id: node.id })}>{t('layers.QuickEdit.remove')}</button>
        )}
      </div>
    );
  };

  const row = ({ node, inside }: Entry): VNode => {
    const label = blockName(node.kind);
    const words = node.kind === 'part' ? nodeLabel(node, parts) : told(node, label);
    const chosen = node.id === selection;
    return <div key={node.id} class="quick-item" ref={chosen ? active : undefined}>
      <button type="button" class="quick-row" aria-expanded={chosen} onClick={() => store.select(chosen ? null : node.id)}>
        <i aria-hidden="true">{SIGNS[node.kind as BlockKind] ?? '▫'}</i>
        <span><small>{label}</small><strong>{words}</strong></span>
      </button>
      {chosen && <fieldset disabled={!writer}>
        {Fields && <Fields node={node} canEdit={writer} />}
        {order(node)}
      </fieldset>}
      {inside.length > 0 && <details class="quick-inside" open={everyNode(inside).some((each) => each.id === selection) || undefined}>
        <summary>{t('layers.QuickEdit.what_each_item_shows', { count: everyNode(inside).length })}</summary>
        {inside.map(row)}
      </details>}
    </div>;
  };

  return <div class="quick">
    <header>
      <h2>{t('layers.QuickEdit.page_content')}</h2>
      {writer && <button type="button" class="quick-add" onClick={() => h.act?.({ what: 'add', id: selection ?? '' })}>{t('layers.QuickEdit.add')}</button>}
    </header>
    <p>{writer ? t('layers.QuickEdit.click_text_on_the_page') : t('layers.QuickEdit.choose_an_item_to_view')}</p>
    {!page.length && <p>{t('layers.QuickEdit.theres_no_editable_content_here')}</p>}
    {page.map(({ node, title, about, list }) => {
      // A shared part and a block that stands alone are rows of their own.
      if (list.length === 1 && list[0].node === node) return row(list[0]);
      const shown = open === node.id || only === node.id;
      return <section key={node.id} class="quick-part" aria-label={title}>
        <button type="button" class="quick-row" aria-expanded={shown} disabled={only === node.id} onClick={() => {
          setOpen(shown ? null : node.id);
          store.select(shown ? null : node.id);
        }}>
          <span><strong>{title}</strong><small>{about}</small></span>
        </button>
        {shown && <div class="quick-list">
          {list.map(row)}
          {!list.length && <p>{t('layers.QuickEdit.nothing_to_write_in_this')}</p>}
          {node.id === selection && order(node)}
        </div>}
      </section>;
    })}
    {writer && site && <AddSection class="quick-section" root={root} selection={selection} site={site} onAdded={(id) => h.write?.(id, true)} />}
  </div>;
}
