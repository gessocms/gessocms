/** Made from crates/gesso-core/src/blocks.json by plugins/blocks.ts. */
declare module 'virtual:blocks' {
  const blocks: Record<string, import('./registry').Block>;
  export default blocks;
}
declare module 'virtual:blocks/menu' {
  const menu: Record<string, { about: string; search?: string }>;
  export default menu;
}
/** Names of the properties that hold words, links and pictures. The others are design. */
declare module 'virtual:blocks/content' {
  const content: string[];
  export default content;
}
