declare module 'virtual:sections' {
  const sections: Record<string, import('./build').Section>;
  export default sections;
}
