/** Made from styles.json and grammar.json of gesso-core. See plugins/styles.ts. */
declare module 'virtual:styles' {
  export function cssOk(key: unknown, value: unknown): value is string;
}
declare module 'virtual:styles/states' {
  const states: [id: string, before: string, after: string][];
  export default states;
}
declare module 'virtual:styles/all' {
  export const props: Record<string, { states?: boolean; value?: string | string[]; theme?: string; px?: boolean }>;
  export const states: Record<import('../state/types').StateName, { on: 'blocks' | 'links' | 'folds'; only?: string[]; also?: string[] }>;
}
