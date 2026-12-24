import type { BlockKind } from '../blocks/registry';

const PATHS: Partial<Record<BlockKind | 'add' | 'section', string>> = {
  add: 'M8 3.5v9M3.5 8h9',
  section: 'M2.5 3.5h11v4h-11zM2.5 10h11M2.5 12.5h7',
  heading: 'M4 3.5v9M12 3.5v9M4 8h8',
  text: 'M2.5 4h11M2.5 8h11M2.5 12h7',
  button: 'M2.5 5h11v6h-11zM6 8h4',
  link: 'M6.8 9.2a2.4 2.4 0 0 0 3.4 0l2-2a2.4 2.4 0 0 0-3.4-3.4l-.6.6M9.2 6.8a2.4 2.4 0 0 0-3.4 0l-2 2a2.4 2.4 0 0 0 3.4 3.4l.6-.6',
  image: 'M2.5 3.5h11v9h-11zM2.5 11l3-3 2.5 2.5L10 8.5l3.5 3',
  icon: 'M8 2.5l1.700 3.5 3.800.5-2.800 2.600.7 3.800L8 11l-3.400 1.900.7-3.800-2.800-2.600 3.800-.5z',
  video: 'M2.5 3.5h11v9h-11zM6.800 6v4l3.200-2z',
  embed: 'M5.5 5 2.5 8l3 3M10.5 5l3 3-3 3',
  divider: 'M2.5 8h11',
  accordion: 'M2.5 4.5h11M2.5 11.5h5M9.5 10.5l2 2 2-2',
  form: 'M2.5 3.5h11v3.5h-11zM2.5 9.5h5v3h-5z',
  'collection-list': 'M2.5 4h.01M2.5 8h.01M2.5 12h.01M5.5 4h8M5.5 8h8M5.5 12h8',
  part: 'M2.5 5.5h8v8h-8zM5.5 5.5v-3h8v8h-3',
};

/** The drawing of a block, in the lists where people choose or find one. */
export function Sign({ kind }: { kind: BlockKind | 'add' | 'section' }) {
  return (
    <svg class="sign" viewBox="0 0 16 16" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d={PATHS[kind] ?? PATHS.section} />
    </svg>
  );
}
