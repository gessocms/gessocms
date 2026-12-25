/// <reference types="vite/client" />

interface ImportMetaEnv {
  readonly VITE_API?: string;
  /** The language of this build, such as pt-BR. */
  readonly LANGUAGE: import('./words/languages').Language;
}
