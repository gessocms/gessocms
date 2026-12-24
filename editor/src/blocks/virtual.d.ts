/** Made from crates/gesso-core/src/blocks.json and icons.json by plugins/blocks.ts. */
declare module 'virtual:blocks' {
  export const props: Record<string, Omit<import('./registry').Prop, 'required'>>;
  /** `props` names those of a block. One with a `!` has to be there. */
  export const blocks: Record<string, Omit<import('./registry').Block, 'props'> & { props: string }>;
}
declare module 'virtual:blocks/menu' {
  export const menu: import('./menu').Choice[];
}
declare module 'virtual:blocks/start' {
  export const start: Record<string, import('./menu').Start | undefined>;
}
declare module 'virtual:icons' {
  export const icons: Record<string, { name: string; search?: string; sites?: string[]; draw: string } | undefined>;
}
/** Names of the properties that hold words, links and pictures. The others are design. */
declare module 'virtual:blocks/content' {
  const content: string[];
  export default content;
}
/** The icons that are marks of other sites. */
declare module 'virtual:icons/sites' {
  const sites: string[];
  export default sites;
}
