/// <reference types="vite/client" />

interface ImportMetaEnv {
  readonly VITE_API?: string;
  /** The language of this build, such as pt-BR. */
  readonly LANGUAGE: import('./words/languages').Language;
}

/** What the server says, by its English text, in the language of this build (plugins/words.ts). */
declare module 'virtual:look-words' {
  const words: Record<string, string>;
  export default words;
}
declare module 'virtual:entry-words' {
  const words: Record<string, string>;
  export default words;
}
declare module 'virtual:style-words' {
  const words: Record<string, string>;
  export default words;
}
declare module 'virtual:server-words' {
  const words: Record<string, string>;
  export default words;
}
