import styles from 'virtual:style-words';
import { blockName, shownName } from '../blocks/registry';
import { calledIn, repeats } from '../layers/called';
import { nodeLabel } from '../layers/label';
import { ownText } from '../parts/ownText';
import type { Node, OwnWords, Shared } from '../state/types';
import { bindingFacts } from './bindings';
import { diffTrees } from './compareTrees';
import type { Pick } from './Picks';
import { t } from '../words';

/** One thing that differs, as a reader sees it. An empty side means there was nothing. */
export interface Detail {
  what: string;
  before: string;
  after: string;
  /** Both sides are addresses of images. */
  image?: boolean;
  /** Both sides are values of a style, which StyleValue.tsx names. An empty one is as the design has it. */
  css?: boolean;
}
/** Everything that differs about one block. */
export interface BlockChange {
  id: string;
  title: string;
  /** Which entry of a list or a table it is in, and which column: `Douro red · Bottle`. */
  of?: string;
  kind: 'added' | 'removed' | 'edited' | 'moved';
  details: Detail[];
}
export interface PageSettings {
  title: string;
  slug: string;
  metadata: Record<string, unknown>;
}

const PROPS: Record<string, string> = {
  text: t('versions.describe.text'),
  label: t('versions.describe.label'),
  alt: t('versions.describe.alt_text'),
  src: t('versions.describe.image'),
  href: t('versions.describe.link'),
  level: t('versions.describe.heading_level'),
  anchor: t('versions.describe.anchor'),
  padding: t('versions.describe.padding'),
  gap: t('versions.describe.gap'),
  format: t('versions.describe.written_as'),
  look: t('versions.describe.style_of_the_site'),
  part: t('versions.describe.shared_part'),
  own: t('versions.describe.what_this_page_says_itself'),
  variant: t('versions.describe.look_of_the_shared_part'),
  variants: t('versions.describe.looks_of_the_shared_part'),
  shared: t('versions.describe.what_its_pages_may_change'),
  repeats: t('versions.describe.word_for_one_more'),
  icon: t('versions.describe.icon'),
  poster: t('versions.describe.picture_before_it_plays'),
  open: t('versions.describe.open_from_the_start'),
  form: t('versions.describe.form'),
  stacked: t('versions.describe.links_below_each_other'),
  classes: t('versions.describe.block_styles'),
  marks: t('blocks.OwnFields.in_front_of_each_line'),
  head: t('versions.describe.first_row_is_a_heading'),
  side: t('versions.describe.first_column_is_a_heading'),
  depth: t('versions.describe.down_to_which_heading'),
  here: t('versions.describe.only_what_stands_in_its'),
  optional: t('versions.describe.hidden_while_empty'),
  decorative: t('versions.describe.only_for_decoration'),
  ask: t('versions.describe.ask_visitors_first'),
  shows: t('versions.describe.what_it_shows'),
};
/** Properties of a shared part with more than one value in them. */
const OWN = ['own', 'variants'];
const SETTINGS: Record<string, string> = {
  title: t('versions.describe.search_title'),
  description: t('versions.describe.short_description'),
  canonical: t('versions.describe.canonical_url'),
  noindex: t('versions.describe.hidden_from_search_engines'),
  social_title: t('versions.describe.social_title'),
  social_description: t('versions.describe.social_description'),
  social_image: t('versions.describe.social_image'),
  redirects: t('versions.describe.old_addresses_that_lead_here'),
};
const FORMATS: Record<string, string> = {
  'date:long': t('versions.describe.4_march_2027'),
  'date:medium': t('versions.describe.4_mar_2027'),
  'date:iso': '2027-03-04',
  'number:0': '1,235',
  'number:2': '1,234.50',
};
const WIDTHS: Record<string, string> = { tablet: t('versions.describe.on_tablets'), mobile: t('versions.describe.on_phones') };
/** In front of a style, in the order that they are said. */
const STATES: Record<string, string> = {
  dark: t('versions.describe.in_dark_mode'),
  hover: t('versions.describe.while_pointed_at'),
  focus: t('versions.describe.with_the_keyboard_focus'),
  'parent-hover': t('versions.describe.while_its_box_is_pointed'),
  active: t('versions.describe.while_pressed'),
  visited: t('versions.describe.once_visited'),
  current: t('versions.describe.on_the_page_it_leads'),
  open: t('versions.describe.while_open'),
  enter: t('versions.describe.before_it_comes_into_view'),
};

const sentence = (text: string) => text.charAt(0).toUpperCase() + text.slice(1);
/** The full words are shown below the title. */
const short = (text: string) => (text.length > 60 ? text.slice(0, 60).replace(/\W*\s\S*$/, '') + '…' : text);

/** `mobile:dark:hover:color` reads as `Color on phones in dark mode while pointed at`. */
export function styleName(key: string): string {
  const when = key.split(':');
  const name = sentence(when.pop()!.replace(/-/g, ' '));
  return (styles[name] ?? name) + when.map((each) => STATES[each] ?? WIDTHS[each] ?? '').join('');
}

const plain = (html: string) =>
  html
    .replace(/<br\s*\/?>|<\/(p|li|div|h\d)>/gi, '\n')
    .replace(/<[^>]+>/g, '')
    .replace(/&nbsp;/g, ' ')
    .replace(/&lt;/g, '<')
    .replace(/&gt;/g, '>')
    .replace(/&quot;/g, '"')
    .replace(/&#39;/g, "'")
    .replace(/&amp;/g, '&')
    .replace(/[^\S\n]+/g, ' ')
    .trim();

const LINK = /<a\b[^>]*?\shref="([^"]*)"[^>]*>([\s\S]*?)<\/a>/gi;
/** Words with the address of each link behind them, so that a link that leads somewhere else is seen. */
const withAddresses = (html: string) => plain(html.replace(LINK, (_, href: string, words: string) => (plain(words) === plain(href) ? words : `${words} (${href})`)));

function shown(value: unknown): string {
  if (value === undefined || value === null || value === '') return '';
  if (typeof value === 'boolean') return value ? t('versions.describe.yes') : t('versions.describe.no');
  if (Array.isArray(value)) return value.map((slug) => '/' + String(slug)).join(', ');
  return String(value);
}

/** Text of a node, whichever way it is stored. */
function wording(node: Node, read = plain): string {
  const props: Record<string, unknown> = node.props;
  const text = node.kind === 'button' ? props.label : props.text;
  return read(node.content ?? (typeof text === 'string' ? text : ''));
}

/** All the text inside a block, and where it leads, to say what came or went with it. */
function allText(node: Node): string {
  const { href } = node.props as Record<string, unknown>;
  const words = wording(node, withAddresses);
  return [typeof href === 'string' && href ? [words, `(${href})`].filter(Boolean).join(' ') : words, ...node.children.map(allText)].filter(Boolean).join('\n');
}

const size = (node: Node): number => node.children.reduce((sum, child) => sum + 1 + size(child), 0);

/** What a block of a shared part leaves to its pages, and how it differs in each other look. */
function ofParts(shared: Shared = {}, looks: Map<string, string>): [what: string, value: string][] {
  const { looks: own = {}, ...rest } = shared;
  return [[PROPS.shared!, plain(ownText(rest))], ...Object.entries(own).flatMap(([id, { style = {}, hidden, ...props }]) => {
    const facts = [...Object.entries(props).map(([key, value]) => [PROPS[key] ?? key, value]), ...Object.entries(style).map(([key, value]) => [styleName(key), value]), ...(hidden ? [[t('versions.describe.left_out'), true]] : [])];
    return facts.map(([what, value]): [string, string] => [`${looks.get(id) ?? id}: ${what}`, value === null ? t('versions.describe.none') : shown(value)]);
  })];
}

function details(before: Node, after: Node, looks: Map<string, string>): Detail[] {
  const out: Detail[] = [];
  const add = (what: string, a: unknown, b: unknown, image = false, css = false) => {
    const [left, right] = [shown(a), shown(b)];
    if (left !== right) out.push({ what, before: left, after: right, ...(image && { image }), ...(css && { css }) });
  };
  if (before.kind !== after.kind) add(t('versions.describe.kind_of_block'), before.kind, after.kind);
  const [a, b]: Record<string, unknown>[] = [before.props, after.props];
  const words = before.kind === 'button' ? 'label' : 'text';
  add(PROPS[words], wording(before, withAddresses), wording(after, withAddresses));
  if (!out.length && (before.content !== after.content || a[words] !== b[words] || a.rich !== b.rich)) {
    out.push({ what: t('versions.describe.text_formatting'), before: t('versions.describe.as_it_was'), after: t('versions.describe.changed_with_the_same_words') });
  }
  for (const key of new Set([...Object.keys(a), ...Object.keys(b)])) {
    if (key === words || key === 'rich') continue;
    if (key === 'format') add(PROPS.format, FORMATS[String(a.format)], FORMATS[String(b.format)]);
    else if (OWN.includes(key)) add(PROPS[key]!, ...([a, b].map((side) => withAddresses(ownText((side[key] ?? {}) as OwnWords))) as [string, string]));
    else if (key === 'shared') {
      const [was, is] = [a, b].map((side) => new Map(ofParts(side.shared as Shared | undefined, looks))) as [Map<string, string>, Map<string, string>];
      for (const what of new Set([...was.keys(), ...is.keys()])) add(what, was.get(what), is.get(what));
    }
    else if (key === 'variant') add(PROPS.variant!, ...([a, b].map(({ variant }) => looks.get(String(variant)) ?? variant) as [unknown, unknown]));
    // An id says nothing to a reader.
    else if (key === 'part') { if (a.part !== b.part) out.push({ what: PROPS.part!, before: t('versions.describe.as_it_was'), after: t('versions.describe.another_shared_part') }); }
    else if (key === 'src' && after.kind === 'video') add(t('versions.describe.video'), a.src, b.src);
    else add(PROPS[key] ?? styleName(key), a[key], b[key], key === 'src' || key === 'poster', key === 'padding' || key === 'gap');
  }
  const [from, to]: Record<string, string | undefined>[] = [before.style ?? {}, after.style ?? {}];
  for (const key of new Set([...Object.keys(from), ...Object.keys(to)])) add(styleName(key), from[key], to[key], false, true);
  const [was, is] = [new Map(bindingFacts(before)), new Map(bindingFacts(after))];
  for (const what of new Set([...was.keys(), ...is.keys()])) add(what, was.get(what), is.get(what));
  // Nobody decides about something that no line speaks of.
  if (!out.length) add(t('versions.describe.settings'), t('versions.describe.as_it_was'), t('versions.describe.changed'));
  return out;
}

const everyNode = (node: Node): Node[] => [node, ...node.children.flatMap(everyNode)];

const firstWords = (node: Node) => {
  const words = everyNode(node).map((one) => wording(one)).find(Boolean) ?? '';
  return words && ` · ${words.replace(/\s+/g, ' ')}`;
};

/** A price is known as `Price · Balayage` and not as a box. */
function called(node: Node, box?: Node): string {
  if (!box || !repeats(box)) return nodeLabel(node);
  return calledIn({ node, parent: box }) + firstWords(node);
}

/** For each block in an entry of a list or a table: which entry it is in, and which column. The words that name an entry are not in it. */
function entriesOf(root: Node, out = new Map<string, string>(), around = ''): Map<string, string> {
  const table = root.kind === 'table';
  const head = table && !!root.props.head && root.children.length > 1 ? root.children[0] : undefined;
  const first = (node: Node) => everyNode(node).find((one) => wording(one));
  for (const child of root.children) {
    if (around) out.set(child.id, around);
    const name = (table || repeats(root)) && child !== head ? first(child) : undefined;
    if (!name) {
      entriesOf(child, out, child === head ? '' : around);
      continue;
    }
    const entry = short(wording(name).replace(/\s+/g, ' '));
    entriesOf(child, out, entry);
    if (head) child.children.forEach((cell, at) => {
      const column = head.children[at] && first(head.children[at]);
      if (column) for (const { id } of everyNode(cell)) out.set(id, `${entry} · ${short(wording(column))}`);
    });
    if (around) out.set(name.id, around);
    else out.delete(name.id);
  }
  return out;
}

/** A section is known by its first words, and one without any by how much is in it. */
const more = (node: Node) => {
  if (!node.children.length || wording(node)) return '';
  const words = firstWords(node);
  if (words) return short(words);
  const count = size(node);
  return count ? t('versions.describe.with_inside', { count, value: count === 1 ? t('versions.describe.block') : t('versions.describe.blocks') }) : '';
};

/**
 * What a visitor, or the next editor, would notice between two trees. A block
 * that came or went stands for everything inside it. `named` are the looks of
 * the shared parts on them, by id.
 */
export function describeBlocks(live: Node, draft: Node, named: Record<string, string> = {}): BlockChange[] {
  const found = diffTrees(live, draft);
  const whole = new Set(
    found.filter(({ kind }) => kind === 'added' || kind === 'removed').map(({ before, after }) => (after ?? before)!.id),
  );
  const blocks = new Map<string, BlockChange>();
  const looks = new Map([...Object.entries(named), ...[live, draft].flatMap(({ props }) => ('variants' in props && props.variants) || []).map(({ id, name }): [string, string] => [id, name])]);
  const boxes = new Map([...everyNode(live), ...everyNode(draft)].map((node) => [node.id, node]));
  const entries = new Map([...entriesOf(live), ...entriesOf(draft)]);
  for (const { kind, before, after, parent } of found) {
    const node = (after ?? before)!;
    const box = parent === null ? undefined : boxes.get(parent);
    const of = entries.get(node.id);
    const title = node.kind === 'page' ? t('versions.describe.the_whole_page')
      : of && kind === 'edited' ? (/^(heading|text)$/.test(node.kind) || shownName(node) === of ? of : `${of} · ${shownName(node) ?? blockName(node.kind)}`) : sentence(short(called(node, box)));
    if (kind === 'added' || kind === 'removed') {
      if (parent !== null && whole.has(parent)) continue;
      const text = allText(node);
      const props: Record<string, unknown> = node.props;
      const picture = node.kind === 'image' && shown(props.src);
      const one = (what: string, value: string, image = false): Detail => ({
        what,
        before: kind === 'removed' ? value : '',
        after: kind === 'added' ? value : '',
        ...(image && { image }),
      });
      blocks.set(node.id, {
        id: node.id,
        kind,
        title: box && repeats(box) ? title : title + more(node),
        details: [
          ...(picture ? [one(t('versions.describe.image'), picture, true)] : []),
          ...(text ? [one(t('versions.describe.text'), text)] : []),
          ...bindingFacts(node).map(([what, value]) => one(what, value)),
        ],
      });
      continue;
    }
    const known = blocks.get(node.id);
    if (kind === 'edited') {
      blocks.set(node.id, { id: node.id, kind, title, ...(of && { of }), details: details(before!, after!, looks) });
    } else if (known) {
      known.details.push({ what: t('versions.describe.position'), before: t('versions.describe.as_it_was'), after: t('versions.describe.moved') });
    } else {
      blocks.set(node.id, { id: node.id, kind, title, details: [] });
    }
  }
  return [...blocks.values()];
}

const FEW = 40;
const few = (words: string[]) => {
  const text = words.join(' ');
  return text.length > FEW ? text.slice(0, FEW).replace(/\s+\S*$/, '') + '…' : text;
};

/** Both sides from shortly before the place where they part. */
export function apart(before: string, after: string): [string, string] {
  const [a, b] = [before, after].map((text) => text.split(/\s+/).filter(Boolean)) as [string[], string[]];
  let first = 0;
  while (first < a.length && first < b.length && a[first] === b[first]) first++;
  const from = [...a.slice(0, first)].join(' ').length > FEW / 2 ? Math.max(0, first - 2) : 0;
  const side = (words: string[]) => (from ? '…' : '') + few(words.slice(from));
  return [side(a), side(b)];
}

const change = ({ what, before, after, image, css }: Detail) => {
  if (image || css || !(before || after)) return t('versions.describe.changed_one', { what });
  if (!before) return t('versions.describe.new_one', { what: few([after]) });
  if (!after) return t('versions.describe.gone', { what: few([before]) });
  const [was, is] = apart(before, after);
  return t('versions.describe.is_now', { before: was, after: is });
};
const andMore = (said: string, more: number) => (more > 0 ? t('versions.describe.and_more', { said, count: more }) : said);

/** The first of some changes and how many more there are, such as `“€4” is now “€48”, and 2 more`. */
export const gistOfDetails = (all: Detail[]): string => (all[0] ? andMore(change(all[0]), all.length - 1) : '');

/** The same between two trees. A change of the words says more than one of the look. */
export function gistOf(before: Node, after: Node): string {
  const all = describeBlocks(before, after);
  const words = (block: BlockChange) => block.kind === 'edited' && block.details.find(({ what }) => what === PROPS.text || what === PROPS.label);
  const block = all.find(words) ?? all[0];
  if (!block) return '';
  const said = words(block);
  const what = few([block.title]);
  return andMore(said ? change(said)
    : block.kind === 'added' ? t('versions.describe.new_one', { what })
    : block.kind === 'removed' ? t('versions.describe.gone', { what })
    : t('versions.describe.changed_one', { what }), all.length - 1);
}

const SINCE = { added: t('versions.history.picks.added'), removed: t('versions.history.picks.removed'), moved: t('versions.history.picks.moved') };

/** What can be put back by itself, in the order of the page: the section it is in, and what became of it. */
export function picksOf(then: Node, now: Node): Pick[] {
  const top = new Map<string, Node>();
  const inside = (node: Node, section: Node) => {
    top.set(node.id, section);
    node.children.forEach((child) => inside(child, section));
  };
  for (const { children } of [then, now]) children.forEach((section) => inside(section, section));
  return describeBlocks(then, now).map(({ id, title, kind, details }) => {
    const section = top.get(id);
    // A section is known by its first words.
    const first = section?.id !== id && everyNode(section ?? now).find((node) => wording(node));
    return {
      id,
      title,
      said: kind === 'edited' ? gistOfDetails(details) : SINCE[kind],
      ...(section && first && first.id !== id && { inside: short(wording(first)) }),
    };
  });
}

/** Title, address and search settings that differ. */
export function describeSettings(live: PageSettings, draft: PageSettings): Detail[] {
  const out: Detail[] = [];
  const add = (what: string, a: unknown, b: unknown) => {
    const [before, after] = [shown(a), shown(b)];
    if (before !== after) out.push({ what, before, after });
  };
  add(t('versions.describe.page_title'), live.title, draft.title);
  add(t('versions.describe.address'), `/${live.slug}`, `/${draft.slug}`);
  for (const [key, what] of Object.entries(SETTINGS)) add(what, live.metadata[key], draft.metadata[key]);
  return out;
}

/** Split two texts into what they share at both ends and what differs between, at word borders. */
export function wordDiff(before: string, after: string): { start: string; was: string; now: string; end: string } {
  const [a, b] = [before.split(/(\s+)/), after.split(/(\s+)/)];
  let head = 0;
  while (head < a.length && head < b.length && a[head] === b[head]) head++;
  let tail = 0;
  while (tail < a.length - head && tail < b.length - head && a[a.length - 1 - tail] === b[b.length - 1 - tail]) tail++;
  return {
    start: a.slice(0, head).join(''),
    was: a.slice(head, a.length - tail).join(''),
    now: b.slice(head, b.length - tail).join(''),
    end: a.slice(a.length - tail).join(''),
  };
}
