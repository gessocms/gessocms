declare module 'virtual:sections' {
  /** The ready-made sections, in the order they are offered. */
  const names: { id: string; group: string; name: string; about: string; search: string }[];
  export default names;
}
declare module 'virtual:sections/trees' {
  const sections: Record<string, import('./build').Section>;
  export default sections;
}
