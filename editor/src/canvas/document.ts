/** Open the canvas document in a sandboxed iframe. It answers `gesso:ready` once it can draw. */
export function openFrame(frame: HTMLIFrameElement): void {
  // Vite dev has no built document, so it inlines the same bytes.
  if (import.meta.env.DEV) void import('./frame').then((m) => (frame.srcdoc = m.FRAME_HTML));
  else frame.src = import.meta.env.BASE_URL + 'canvas.html';
}
