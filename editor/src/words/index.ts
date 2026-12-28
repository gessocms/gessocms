import type { ComponentChildren } from 'preact';

/** The files in en/. A new folder in src/ gets one of its own. */
interface Files {
  actions: typeof import('./en/actions.json');
  api: typeof import('./en/api.json');
  app: typeof import('./en/app.json');
  assist: typeof import('./en/assist.json');
  auth: typeof import('./en/auth.json');
  blocks: typeof import('./en/blocks.json');
  brand: typeof import('./en/brand.json');
  canvas: typeof import('./en/canvas.json');
  collections: typeof import('./en/collections.json');
  connect: typeof import('./en/connect.json');
  demo: typeof import('./en/demo.json');
  imports: typeof import('./en/imports.json');
  installations: typeof import('./en/installations.json');
  outside: typeof import('./en/outside.json');
  languages: typeof import('./en/languages.json');
  layers: typeof import('./en/layers.json');
  locations: typeof import('./en/locations.json');
  look: typeof import('./en/look.json');
  media: typeof import('./en/media.json');
  pages: typeof import('./en/pages.json');
  panels: typeof import('./en/panels.json');
  parts: typeof import('./en/parts.json');
  publish: typeof import('./en/publish.json');
  richtext: typeof import('./en/richtext.json');
  sections: typeof import('./en/sections.json');
  share: typeof import('./en/share.json');
  shell: typeof import('./en/shell.json');
  state: typeof import('./en/state.json');
  suggest: typeof import('./en/suggest.json');
  ui: typeof import('./en/ui.json');
  versions: typeof import('./en/versions.json');
}

export type Key = { [File in keyof Files]: `${File}.${keyof Files[File] & string}` }[keyof Files];

/**
 * A text of the interface, by its name in en/. The build puts the text itself here
 * (see plugins/words.ts), so the name has to be written out, and what is filled in
 * has to be listed. Elements can be filled in between the tags of another element.
 */
export function t(key: Key, filled?: Record<string, ComponentChildren>): string {
  throw new Error(`plugins/words.ts did not fill in ${key}, ${Object.keys(filled ?? {}).length}`);
}
