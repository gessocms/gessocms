import type { Plugin } from 'vite';
import source from '../../crates/gesso-core/src/sections.json' with { type: 'json' };

const ID = 'virtual:sections';

// The ready-made sections belong to gesso-core, which builds what is stored.
// The editor shows the same one at once, so both read this file.
export function sectionCatalogue(): Plugin {
  return {
    name: 'section-catalogue',
    resolveId: (id) => (id === ID ? '\0' + id : undefined),
    load: (id) => (id === '\0' + ID ? `export default ${JSON.stringify(source)}` : undefined),
  };
}
