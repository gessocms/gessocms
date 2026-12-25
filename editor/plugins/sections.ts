import type { Plugin } from 'vite';
import { named } from './blocks.ts';
import source from '../../crates/gesso-core/src/sections.json' with { type: 'json' };

const ID = 'virtual:sections';
const TREES = 'virtual:sections/trees';

// The ready-made sections belong to gesso-core, which builds what is stored.
// The editor shows the same one at once, so both read this file.
// What a new section says on the page stays as it is: the server knows its samples by their words.
export function sectionCatalogue(say: (english: string) => string = (english) => english): Plugin {
  // To choose one takes what it is called. The blocks load beside it, and the examples nobody may publish stay with the server.
  const names = Object.entries(source).map(([id, { group, name, about, search }]) => ({ id, group: say(group), ...named({ name, about, search }, say) }));
  const trees = Object.fromEntries(Object.entries(source).map(([id, { texts, tree }]) => [id, { texts, tree }]));
  return {
    name: 'section-catalogue',
    resolveId: (id) => (id === ID || id === TREES ? '\0' + id : undefined),
    load: (id) => {
      const found = id === '\0' + ID ? names : id === '\0' + TREES ? trees : undefined;
      return found && `export default ${JSON.stringify(found)}`;
    },
  };
}
