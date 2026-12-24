export const PLUS = 'M12 5v14 M5 12h14';
export const MORE = 'M5 12h.01 M12 12h.01 M19 12h.01';
export const GRIP = 'M9 6h.01 M15 6h.01 M9 12h.01 M15 12h.01 M9 18h.01 M15 18h.01';
export const UP = 'M12 19V5 M6 11l6-6 6 6';
export const DOWN = 'M12 5v14 M6 13l6 6 6-6';
export const EXPAND = 'M7 10l5 5 5-5';
export const LEFT = 'M15 5l-7 7 7 7';
export const RIGHT = 'M9 5l7 7-7 7';
export const CROSS = 'M6 6l12 12 M18 6L6 18';
export const SEARCH = 'M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14z M16 16l5 5';
export const FILTER = 'M4 6h16 M7 12h10 M10 18h4';
export const COLUMNS = 'M4 5h16v14H4z M10 5v14 M15 5v14';
export const VIEWS = 'M7 4h10v16l-5-4-5 4z';
export const COMMENT = 'M4 5h16v11H9l-5 4z';
export const CLOCK = 'M12 4a8 8 0 1 0 0 16 8 8 0 0 0 0-16z M12 8v4l3 2';
export const EYE = 'M2 12s4-7 10-7 10 7 10 7-4 7-10 7S2 12 2 12z M12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6z';
export const CALENDAR = 'M4 6h16v14H4z M4 10h16 M8 3v5 M16 3v5';
export const AWAY = 'M7 17L17 7 M9 7h8v8';
export const CHECK = 'M5 12l5 5 9-10';

export function Icon({ path, size = 16 }: { path: string; size?: number }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      stroke-width={path === MORE || path === GRIP ? 2.6 : 1.6}
      stroke-linecap="round"
      stroke-linejoin="round"
      aria-hidden="true"
    >
      <path d={path} />
    </svg>
  );
}
