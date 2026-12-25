/**
 * Open the canvas document in a sandboxed iframe. It answers `gesso:ready` once it can draw.
 * A `closed` one shows only what this site has: the browser asks no other computer for anything.
 */
export function openFrame(frame: HTMLIFrameElement, closed = false): void {
  // Vite dev has no built document, so it inlines the same bytes.
  if (import.meta.env.DEV) void import('./frame').then((m) => (frame.srcdoc = closed ? m.FRAME_HTML.replace(/(img-src[^;]*?) https:/, '$1') : m.FRAME_HTML));
  else frame.src = import.meta.env.BASE_URL + (closed ? 'canvas.html?closed' : 'canvas.html');
}
