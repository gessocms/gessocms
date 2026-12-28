const PATHS = {
  bold: 'M7 5h6a3.5 3.5 0 0 1 0 7H7zM7 12h7a3.5 3.5 0 0 1 0 7H7z',
  italic: 'M10 5h7M7 19h7M14 5l-4 14',
  underline: 'M7 4v7a5 5 0 0 0 10 0V4M6 20h12',
  strike: 'M4 12h16M16 7.5C15.4 6 14 5 12 5c-2.5 0-4 1.3-4 3 0 .6.2 1.1.5 1.5M8 16.5C8.6 18 10 19 12 19c2.5 0 4-1.3 4-3 0-.3 0-.6-.2-.9',
  code: 'M9 7l-5 5 5 5M15 7l5 5-5 5',
  highlight: 'M4 20h7M14.5 4.5l5 5L11 18H6v-5z',
  link: 'M10 14a4 4 0 0 0 5.7 0l3-3A4 4 0 0 0 13 5.3l-1 1M14 10a4 4 0 0 0-5.7 0l-3 3A4 4 0 0 0 11 18.7l1-1',
  bullets: 'M9 6h11M9 12h11M9 18h11M4.5 6h.01M4.5 12h.01M4.5 18h.01',
  numbers: 'M10 6h10M10 12h10M10 18h10M4 5.5L5.5 4.5V9M4 15.5c0-1.8 2.6-1.8 2.6-.2 0 1-2.6 1.8-2.6 3.2h2.8',
  tasks: 'M4 7l1.5 1.5 3-3M4 16.5L5.5 18l3-3M12.5 7H20M12.5 16.5H20',
  quote: 'M5 5v14M10 7h9M10 12h9M10 17h6',
  codeblock: 'M4 5h16v14H4zM10 9.5L7.5 12l2.5 2.5M14 9.5l2.5 2.5-2.5 2.5',
  table: 'M4 5h16v14H4zM4 10h16M10 5v14',
  image: 'M4 5h16v14H4zM4 16.5l4.5-4.5 4 4 3-3 4.5 4.5M15.5 9h.01',
  library: 'M4 8h13v11H4zM7 8V5h13v11h-3',
  video: 'M4 6h11v12H4zM15 10.5l5-3v9l-5-3',
  audio: 'M9 17.5V6l10-2v11.5M9 17.5a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0zM19 15.5a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0z',
  file: 'M6 3.5h8l4 4v13H6zM14 3.5v4h4M9 12h6M9 16h6',
  gallery: 'M4 4.5h7v7H4zM13 4.5h7v7h-7zM4 13.5h7v6H4zM13 13.5h7v6h-7z',
  callout: 'M4 5h16v14H4zM8 9.5v3.5M8 15.5h.01M11.5 10H17M11.5 14H17',
  fold: 'M5 7l3 3 3-3M13 8.5h6M5 15.5h14M5 19h10',
  button: 'M4 8h16v8H4zM8 12h8',
  divider: 'M4 12h16M8 7h8M8 17h8',
  embed: 'M4 5h16v14H4zM10.5 9v6l4.5-3z',
  undo: 'M8 5L4 9l4 4M4 9h10a5 5 0 0 1 0 10h-3',
  redo: 'M16 5l4 4-4 4M20 9H10a5 5 0 0 0 0 10h3',
  find: 'M10.5 5a5.5 5.5 0 1 0 0 11 5.5 5.5 0 0 0 0-11zM14.5 14.5L20 20',
  expand: 'M9 4H4v5M15 4h5v5M9 20H4v-5M15 20h5v-5',
  ai: 'M11 4l1.8 5.2L18 11l-5.2 1.8L11 18l-1.8-5.2L4 11l5.2-1.8zM18.5 15.5v5M16 18h5',
  plus: 'M12 5v14M5 12h14',
  text: 'M5 6h14M12 6v13',
  up: 'M7 14l5-5 5 5',
  down: 'M7 10l5 5 5-5',
  back: 'M14 7l-5 5 5 5',
  on: 'M10 7l5 5-5 5',
  close: 'M6 6l12 12M18 6L6 18',
  trash: 'M5 7h14M10 7V4.5h4V7M7 7l1 12.5h8L17 7',
  more: 'M5.5 12a.5.5 0 1 0 1 0 .5.5 0 1 0-1 0M11.5 12a.5.5 0 1 0 1 0 .5.5 0 1 0-1 0M17.5 12a.5.5 0 1 0 1 0 .5.5 0 1 0-1 0',
  moon: 'M19.5 14.5A8 8 0 0 1 9.5 4.5a8 8 0 1 0 10 10z',
  sun: 'M12 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8zM12 3v1.5M12 19.5V21M3 12h1.5M19.5 12H21M5.6 5.6l1.1 1.1M17.3 17.3l1.1 1.1M5.6 18.4l1.1-1.1M17.3 6.7l1.1-1.1',
};

export type IconName = keyof typeof PATHS;

/** A drawing, or up to two letters such as H2. */
export function Icon({ name }: { name: string }) {
  const path = PATHS[name as IconName];
  if (!path) return <span class="rt-letters" aria-hidden="true">{name}</span>;
  return (
    <svg class="rt-icon" viewBox="0 0 24 24" aria-hidden="true">
      <path d={path} />
    </svg>
  );
}
