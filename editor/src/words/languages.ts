/**
 * The languages of the editor. Each has a folder here with the same files as en/, and is a build of its own
 * (scripts/languages.mjs). `read` says whether somebody who grew up with it has read all of it. `offer` is on the
 * sign-in page of a browser that asks for it.
 */
export const LANGUAGES = [
  { tag: 'en', name: 'English', offer: 'Continue in English', read: true },
  { tag: 'pt-BR', name: 'Português (Brasil)', offer: 'Continuar em português', read: false },
  { tag: 'es', name: 'Español', offer: 'Continuar en español', read: false },
] as const;
export type Language = (typeof LANGUAGES)[number]['tag'];
