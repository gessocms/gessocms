import { blockOf } from '../blocks/registry';
import type { Node, SectionTexts } from '../state/types';

/** One block of a section. See crates/gesso-core/src/sections.rs, which builds what is stored. */
interface Blueprint {
  kind: string;
  props?: Record<string, unknown>;
  style?: Record<string, string>;
  /** Property → name of the text it shows. */
  says?: Record<string, string>;
  /** What it takes from a list of posts. The list, and what an empty one says, may be `{name}` of a text. */
  binding?: NonNullable<Node['binding']>;
  /** Name of a text with entries: the children are there once for each. */
  each?: string;
  children?: Blueprint[];
}

export interface Section {
  texts: Record<string, { name: string; default: string | Record<string, string>[] }>;
  tree: Blueprint;
}

/** The blocks of a section, the same as `Section::build` makes on the server. */
export function buildSection(section: Section, texts: SectionTexts, newId: () => string): Node {
  type Entry = Record<string, string>;
  const said = (name: string) => texts[name] ?? section.texts[name]?.default;
  const build = (from: Blueprint, entry: Entry): Node => {
    const id = newId();
    const props: Record<string, unknown> = { ...from.props };
    for (const [prop, name] of Object.entries(from.says ?? {})) {
      const words = entry[name] ?? said(name);
      // An address or a description that was left empty is not there.
      if (words || blockOf(from.kind)?.text === prop) props[prop] = words;
    }
    const own = (value: string) => value.replace(/^\{(.+)\}$/, (_, name: string) => String(entry[name] ?? said(name)));
    const list = from.binding?.list;
    const binding = from.binding && { ...from.binding, collection: own(from.binding.collection), ...(list && { list: { ...list, ...(list.empty && { empty: own(list.empty) }) } }) };
    const each = from.each === undefined ? undefined : said(from.each);
    const example = from.each === undefined ? undefined : section.texts[from.each]?.default;
    const entries = Array.isArray(each) ? each.map((own) => ({ ...(Array.isArray(example) ? example[0] : {}), ...own })) : [entry];
    const children = entries.flatMap((one) => (from.children ?? []).map((child) => build(child, one)));
    return { id, kind: from.kind, props, ...(from.style && { style: from.style }), ...(binding && { binding }), children } as unknown as Node;
  };
  return build(section.tree, {});
}
