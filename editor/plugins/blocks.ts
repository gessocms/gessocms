import type { Plugin } from 'vite';
import source from '../../crates/gesso-core/src/blocks.json' with { type: 'json' };

type Block = {
  name: string;
  about: string;
  search?: string;
  plain?: boolean;
  box?: boolean;
  text?: string;
  looks?: string;
  states?: boolean;
  props: Record<string, { type: string; required?: boolean; options?: string[]; min?: number; max?: number; content?: boolean }>;
  start?: object;
};

// The registry of blocks belongs to gesso-core. The part that every page needs
// is small: what an agent may do and the sentences of the menu stay out of it.
export function blockRegistry(): Plugin {
  const blocks = Object.entries(source as Record<string, Block>);
  const pick = (of: (block: Block) => object) =>
    `export default ${JSON.stringify(Object.fromEntries(blocks.map(([kind, block]) => [kind, of(block)])))}`;
  const modules: Record<string, () => string> = {
    'virtual:blocks': () =>
      pick(({ name, box, text, looks, states, plain, props, start }) => ({
        name,
        box,
        text,
        looks,
        states,
        plain,
        start,
        props: Object.fromEntries(
          Object.entries(props).map(([key, { type, required, options, min, max }]) => [key, { type, required, options, min, max }]),
        ),
      })),
    'virtual:blocks/menu': () => pick(({ about, search }) => ({ about, search })),
    // A name means the same on every block that has it.
    'virtual:blocks/content': () => {
      const content = blocks.flatMap(([, { props }]) => Object.keys(props).filter((name) => props[name].content));
      return `export default ${JSON.stringify([...new Set(content)])}`;
    },
  };
  return {
    name: 'block-registry',
    resolveId: (id) => (Object.hasOwn(modules, id) ? '\0' + id : undefined),
    load: (id) => modules[id.slice(1)]?.(),
  };
}
