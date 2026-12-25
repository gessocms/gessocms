import type { Plugin } from 'vite';
import { named } from './blocks.ts';
import source from '../../crates/gesso-core/src/sections.json' with { type: 'json' };

const ID = 'virtual:sections';

// The ready-made sections belong to gesso-core, which builds what is stored.
// The editor shows the same one at once, so both read this file.
// What a new section says on the page stays as it is: the server knows its samples by their words.
export function sectionCatalogue(say?: (english: string) => string): Plugin {
  const sections = say ? Object.fromEntries(Object.entries(source).map(([id, section]) => [id, named(section, say)])) : source;
  return {
    name: 'section-catalogue',
    resolveId: (id) => (id === ID ? '\0' + id : undefined),
    load: (id) => (id === '\0' + ID ? `export default ${JSON.stringify(sections)}` : undefined),
  };
}
