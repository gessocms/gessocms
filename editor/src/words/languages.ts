/**
 * The languages of the editor. Each has a folder here with the same files as en/, and is a build of its own
 * (scripts/languages.mjs). `read` says whether somebody who grew up with it has read all of it.
 */
export const LANGUAGES = [
  { tag: 'en', name: 'English', read: true },
  { tag: 'pt-BR', name: 'Português (Brasil)', read: false },
  { tag: 'es', name: 'Español', read: false },
] as const;
export type Language = (typeof LANGUAGES)[number]['tag'];
