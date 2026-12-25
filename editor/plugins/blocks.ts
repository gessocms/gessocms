import type { Plugin } from 'vite';
import source from '../../crates/gesso-core/src/blocks.json' with { type: 'json' };
import icons from '../../crates/gesso-core/src/icons.json' with { type: 'json' };

type Prop = { type: string; content?: boolean; required?: boolean; options?: string[]; min?: number; max?: number };
type Named = { name: string; about: string; search?: string; start?: object };
type Block = Named & {
  plain?: boolean;
  box?: boolean;
  text?: string;
  looks?: string;
  states?: boolean;
  opens?: boolean;
  drawn?: boolean;
  props: Record<string, Prop>;
  choices?: (Named & { id: string })[];
};

/** The words of `one` in another language. People may still look for it in English. */
export function named<T extends { name: string; about?: string; search?: string }>(one: T, say: (english: string) => string): T {
  const search = one.search && say(one.search);
  return { ...one, name: say(one.name), ...(one.about && { about: say(one.about) }), ...(search && { search: search === one.search ? search : `${search} ${one.name.toLowerCase()} ${one.search}` }) };
}

let blocks = Object.entries(source as Record<string, Block>);

/** One prop name means the same on every block, so what it takes is written once. */
function props(): Record<string, Omit<Prop, 'required' | 'content'>> {
  const all = blocks.flatMap(([, block]) => Object.entries(block.props));
  return Object.fromEntries(all.map(([key, { type, options, min, max }]) => [key, { type, options, min, max }]));
}

/** What a block says. The rest of it is design. */
const content = [...new Set(blocks.flatMap(([, block]) => Object.keys(block.props).filter((name) => block.props[name].content)))];

/** What the menus offer, in their order. A shared part and a block of an add-on are chosen by their own names. */
function menu(): object[] {
  return blocks
    .filter(([kind]) => kind !== 'part' && kind !== 'addon')
    .flatMap(([kind, block]) =>
      (block.choices ?? [{ id: kind, ...block }]).map(({ id, name, about, search, start }) => ({ id, kind, name, about, search, start: start ?? block.start })),
    );
}

// The registry of blocks belongs to gesso-core. The part that every page needs
// is small: what a new block starts with, what an agent may do and the
// sentences of the menu stay out of it.
export function blockRegistry(say?: (english: string) => string): Plugin {
  if (say) blocks = blocks.map(([kind, block]) => [kind, { ...named(block, say), ...(block.choices && { choices: block.choices.map((one) => named(one, say)) }) }]);
  const drawn = say ? Object.fromEntries(Object.entries(icons).map(([id, icon]) => [id, named(icon, say)])) : icons;
  const json = (name: string, value: object) => `export const ${name} = ${JSON.stringify(value)};`;
  const modules: Record<string, () => string> = {
    'virtual:blocks': () =>
      json('props', props()) +
      json(
        'blocks',
        Object.fromEntries(
          blocks.map(([kind, { name, box, text, looks, states, opens, plain, drawn, props, choices }]) => [
            kind,
            { name, box, text, looks, states, opens, plain, drawn, called: choices && Object.fromEntries(choices.map((one) => [one.id, one.name])), props: Object.entries(props).map(([key, { required }]) => key + (required ? '!' : '')).join(' ') },
          ]),
        ),
      ),
    'virtual:blocks/menu': () => json('menu', menu()),
    'virtual:blocks/start': () => json('start', Object.fromEntries(blocks.map(([kind, { start }]) => [kind, start]))),
    'virtual:blocks/content': () => `export default ${JSON.stringify(content)}`,
    'virtual:icons': () => json('icons', drawn),
    'virtual:icons/sites': () => `export default ${JSON.stringify(Object.entries(icons).flatMap(([id, icon]) => ('sites' in icon ? [id] : [])))}`,
  };
  return {
    name: 'block-registry',
    resolveId: (id) => (Object.hasOwn(modules, id) ? '\0' + id : undefined),
    load: (id) => modules[id.slice(1)]?.(),
  };
}
