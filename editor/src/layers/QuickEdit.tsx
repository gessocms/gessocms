import type { VNode } from 'preact';
import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import { host } from '../panels/design/host';
import type { Node } from '../state';
import type { Parts } from '../parts/parts';
import { loadAddonBlocks } from '../blocks/addons';
import { blockName, type BlockKind } from '../blocks/registry';
import { PlaceUse } from '../locations/PlaceUse';
import { Sign } from './Sign';
import { AddSection } from '../sections/AddSection';
import { emptyOps, isCell, mayRemove, placeOf, repeats, wordOf } from './acts';
import { extraText, nodeLabel } from './label';
import { can } from '../state/role';
import { written } from './written';
import { t } from '../words';

/** A block somebody can edit. A list holds those that every one of its items shows. */
interface Entry {
  node: Node;
  inside: Entry[];
  /** One of several, such as a price, with what can be written in it. This is what people call it. */
  word?: string;
}

export function entries(node: Node): Entry[] {
  const word = wordOf(node);
  const inside = node.children.flatMap((child) => {
    const lines = entries(child);
    if (!word || !lines.length || child.kind === 'collection-list' || child.kind === 'part') return lines;
    return [{ node: child, inside: lines.filter((line) => line.node !== child), word }];
  });
  if (node.kind === 'collection-list') return [{ node, inside }];
  if (node.kind === 'part') return [{ node, inside: [] }];
  return written(node.kind) ? [{ node, inside: [] }, ...inside] : inside;
}

const everyNode = (list: Entry[]): Node[] => list.flatMap(({ node, inside }) => [node, ...everyNode(inside)]);
/** The lines one by one, without the boxes around them and without what the items of a list show. */
const lines = (list: Entry[]): Node[] => list.flatMap(({ node, inside, word }) => [...(!word || written(node.kind) ? [node] : []), ...(word ? lines(inside) : [])]);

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

/** The boxes that say what their entries are called, without those in an entry of another. */
const groups = (node: Node): Node[] => (repeats(node) ? [node] : node.children.flatMap(groups));
/** The first row of a table says what stands in its columns. */
const entriesIn = (box: Node) => box.children.length - Number(box.kind === 'table' && !!box.props.head && box.children.length > 1);

/** How many entries, in the words of the sections that come with Gesso. Somebody may have chosen another word. */
const COUNTS: Record<string, (count: number) => string> = {
  button: (count) => t('layers.counts.button', { count }),
  class: (count) => t('layers.counts.class', { count }),
  day: (count) => t('layers.counts.day', { count }),
  date: (count) => t('layers.counts.date', { count }),
  dish: (count) => t('layers.counts.dish', { count }),
  fact: (count) => t('layers.counts.fact', { count }),
  file: (count) => t('layers.counts.file', { count }),
  number: (count) => t('layers.counts.number', { count }),
  place: (count) => t('layers.counts.place', { count }),
  point: (count) => t('layers.counts.point', { count }),
  promise: (count) => t('layers.counts.promise', { count }),
  tab: (count) => t('layers.counts.tab', { count }),
  tile: (count) => t('layers.counts.tile', { count }),
  year: (count) => t('layers.counts.year', { count }),
  detail: (count) => t('layers.counts.detail', { count }),
  feature: (count) => t('layers.counts.feature', { count }),
  row: (count) => t('layers.counts.row', { count }),
  line: (count) => t('layers.counts.line', { count }),
  link: (count) => t('layers.counts.link', { count }),
  logo: (count) => t('layers.counts.logo', { count }),
  occasion: (count) => t('layers.counts.occasion', { count }),
  offer: (count) => t('layers.counts.offer', { count }),
  person: (count) => t('layers.counts.person', { count }),
  picture: (count) => t('layers.counts.picture', { count }),
  plan: (count) => t('layers.counts.plan', { count }),
  price: (count) => t('layers.counts.price', { count }),
  project: (count) => t('layers.counts.project', { count }),
  question: (count) => t('layers.counts.question', { count }),
  quote: (count) => t('layers.counts.quote', { count }),
  service: (count) => t('layers.counts.service', { count }),
  step: (count) => t('layers.counts.step', { count }),
};
export const counted = (word: string, count: number): string => COUNTS[word]?.(count) ?? `${count} × ${word}`;

/** The names of the blocks that add-ons bring, by what a page calls them. */
export type Names = ReadonlyMap<string, string>;
const nameOf = (node: Node, names?: Names): string => (node.kind === 'addon' && names?.get((node.props as { block?: string }).block ?? '')) || blockName(node.kind);
/** Each location writes sections of its own here. */
const isPlace = (node: Node) => (node.props as { local?: string }).local === 'place';

/** The page from top to bottom, by its sections. A section is known by its first heading, or by what is in it. */
export function partsOfPage(root: Node, parts?: Parts, names?: Names): Part[] {
  return root.children.map((node) => {
    const list = entries(node);
    if (node.kind === 'part') return { node, title: nodeLabel(node, parts), about: blockName('part'), list };
    if (isPlace(node) && !list.length) return { node, title: extraText(node) || t('locations.Parts.place'), about: t('locations.Design.place'), list };
    // The words in a list come from its items and do not name the section.
    const nodes = lines(list);
    const heading = nodes.find((each) => each.kind === 'heading' && extraText(each));
    const other = nodes.find((each) => each !== heading && extraText(each));
    const boxes = groups(node);
    const box = boxes[0];
    const count = boxes.reduce((sum, each) => sum + (repeats(each) === repeats(box!) ? entriesIn(each) : 0), 0);
    const set = box && !['container', 'columns'].includes(box.kind) ? box : undefined;
    const named = set ?? (other ? undefined : nodes[0]);
    const title = heading ? told(heading, '') : named ? nameOf(named, names) : other ? told(other, '') : blockName(node.kind);
    const about = box ? counted(repeats(box), count) : heading && other ? told(other, '') : nodes[0] ? nameOf(nodes[0], names) : t('layers.QuickEdit.only_decoration');
    return { node, title, about: about === title ? blockName(node.kind) : about, list };
  });
}

const called = (word: string) => word.charAt(0).toUpperCase() + word.slice(1);

const hasAddon = (node: Node): boolean => node.kind === 'addon' || node.children.some(hasAddon);

/** Written on the page itself. */
const INLINE = new Set(['heading', 'text']);

type Fields = typeof import('../panels/design/ContentFields').ContentFields;
type Props = { root: Node; selection: string | null; writer: boolean };

export function QuickEdit({ root, selection, writer }: Props) {
  const h = host();
  const { store, useDoc } = h;
  const parts = useDoc((s) => s.parts);
  const site = useDoc((s) => s.page?.siteId);
  const [Fields, setFields] = useState<Fields | null>(null);
  const active = useRef<HTMLElement>(null);
  const [names, setNames] = useState<Names>();
  const added = useMemo(() => hasAddon(root), [root]);
  useEffect(() => {
    if (added && site) loadAddonBlocks(site).then((all) => setNames(new Map(all.map(({ block, name }) => [block, name]))), () => {});
  }, [added, site]);
  const page = useMemo(() => partsOfPage(root, parts, names), [root, parts, names]);
  const inUse = page.find(({ node }) => node.id === selection || (!!selection && !!placeOf(node, selection)))?.node.id;
  /** What somebody unfolded here. A click on the page only marks where it was. */
  const [open, setOpen] = useState<string | null>(null);
  useEffect(() => {
    if (inUse !== open) setOpen(null);
  }, [inUse]);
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

  /** Marks what is selected, and unfolds or folds what is in it. */
  const unfold = (id: string, shown: boolean) => {
    setOpen(shown ? null : id);
    store.select(shown ? null : id);
  };

  const order = (node: Node, word = '') => {
    const at = placeOf(root, node.id);
    if (!at || !writer) return null;
    // A cell stays in its row. What moves and goes is the row, below it.
    if (isCell(at)) return mayRemove(at, can('design')) && emptyOps(at).length > 0 && (
      <div class="quick-order"><button type="button" class="is-away" onClick={() => h.act?.({ what: 'remove', id: node.id })}>{t('canvas.hands.empty_this_cell')}</button></div>
    );
    const last = at.parent.children.length - 1;
    return (
      <div class="quick-order">
        <button type="button" disabled={!at.index} onClick={() => h.act?.({ what: 'up', id: node.id })}>{t('layers.QuickEdit.move_up')}</button>
        <button type="button" disabled={at.index === last} onClick={() => h.act?.({ what: 'down', id: node.id })}>{t('layers.QuickEdit.move_down')}</button>
        {word && <button type="button" onClick={() => h.act?.({ what: 'copy', id: node.id })}>{t('layers.QuickEdit.copy')}</button>}
        {mayRemove(at, can('design')) && (
          <button type="button" class="is-away" onClick={() => h.act?.({ what: 'remove', id: node.id })}>{word ? t('layers.QuickEdit.remove_this', { word }) : t('layers.QuickEdit.remove')}</button>
        )}
      </div>
    );
  };

  const fields = (node: Node, word?: string) => <fieldset disabled={!writer}>
    {Fields && <Fields node={node} canEdit={writer} />}
    {order(node, word)}
  </fieldset>;

  /** One of several: its first words, and in it the lines and the tools for all of it. A single line opens at once. */
  const group = ({ node, inside, word }: Entry): VNode => {
    const own = written(node.kind) ? [node] : [];
    const all = [...own, ...lines(inside)];
    const texts = all.filter((each) => each.kind !== 'image').map(extraText).filter(Boolean);
    const says = texts.length ? texts : all.map(extraText).filter(Boolean);
    const shown = node.id === selection || everyNode(inside).some((each) => each.id === selection);
    const only = all.length === 1 ? all[0]! : undefined;
    return <div key={node.id} class="quick-item" ref={node.id === selection ? (el) => void (active.current = el) : undefined}>
      <button type="button" class="quick-row quick-whole" aria-expanded={shown} onClick={() => store.select(shown ? null : (only ?? node).id)}>
        <span><strong>{says[0] ?? called(word!)}</strong><small>{says.slice(1).join(' · ') || called(word!)}</small><span class="sr-only">, {word}</span></span>
      </button>
      {shown && <div class="quick-inside">
        {[...own, ...(only && !own.length ? [only] : [])].map((each) => <fieldset key={each.id} disabled={!writer}>{Fields && <Fields node={each} canEdit={writer} />}</fieldset>)}
        {!only && inside.map((each) => row(each, node.id))}
        {order(node, word)}
      </div>}
    </div>;
  };

  /** Folding a line of a price leaves the price open. */
  const row = ({ node, inside, word }: Entry, around: string | null = null): VNode => {
    if (word && inside.length) return group({ node, inside, word });
    const label = nameOf(node, names);
    const words = told(node, label);
    const chosen = node.id === selection;
    return <div key={node.id} class="quick-item" ref={chosen ? (el) => void (active.current = el) : undefined}>
      <button type="button" class="quick-row" aria-expanded={chosen} onClick={() => store.select(chosen ? around : node.id)}>
        <Sign kind={node.kind as BlockKind} />
        <span><strong>{words}</strong>{words !== label && <span class="sr-only">, {label}</span>}</span>
      </button>
      {chosen && fields(node, word)}
      {inside.length > 0 && <details class="quick-inside" open={everyNode(inside).some((each) => each.id === selection) || undefined}>
        <summary>{t('layers.QuickEdit.what_each_item_shows', { count: everyNode(inside).length })}</summary>
        {inside.map((each) => row(each))}
      </details>}
    </div>;
  };

  const add = (id: string) => writer && (
    <button type="button" class="quick-add" onClick={() => h.act?.({ what: 'add', id })}><Sign kind="add" />{t('layers.QuickEdit.add_something_here')}</button>
  );

  return <div class="quick">
    <h2>{t('layers.QuickEdit.page_content')}</h2>
    <p>{!page.length ? t('layers.QuickEdit.theres_no_editable_content_here') : writer ? t('layers.QuickEdit.click_text_on_the_page') : t('layers.QuickEdit.choose_an_item_to_view')}</p>
    {!page.length && add('')}
    {page.map(({ node, title, about, list }) => {
      // A shared part and a block that stands alone have nothing to unfold but their own fields.
      const alone = list.length === 1 && list[0].node === node && !list[0].inside.length;
      const used = inUse === node.id;
      const shown = open === node.id || (only === node.id && !alone);
      /** What the page itself has no place for, such as where a button leads. */
      const asks = used && !shown ? everyNode(list).filter((each) => written(each.kind) || each.kind === 'part').find((each) => each.id === selection && !INLINE.has(each.kind)) : undefined;
      return <section key={node.id} class="quick-part" aria-label={title} data-used={used || undefined} ref={used ? (el) => void (active.current = el) : undefined}>
        <button type="button" class="quick-row" aria-expanded={shown || (alone && !!asks)} disabled={only === node.id && !alone} onClick={() => unfold(node.id, shown || (alone && !!asks))}>
          <span><strong>{title}</strong><small>{about}</small></span>
        </button>
        {alone ? (shown || asks) && <div class="quick-item">{fields(node)}</div> : shown ? <div class="quick-list">
          {list.map((each) => row(each))}
          {!list.length && (isPlace(node) && site ? <PlaceUse site={site} id={node.id} /> : <p>{t('layers.QuickEdit.nothing_to_write_in_this')}</p>)}
          {add(selection ?? node.id)}
          {node.id === selection && order(node)}
        </div> : asks && <div class="quick-list">{row({ node: asks, inside: [] })}</div>}
      </section>;
    })}
    {writer && site && <AddSection class="quick-section" root={root} selection={selection} site={site} onAdded={(id) => h.write?.(id, true)} />}
  </div>;
}
