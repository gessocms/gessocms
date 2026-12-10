import type { GessoHost } from '../../state';

declare global {
  var __gesso: GessoHost | undefined;
}

/** The main bundle installs this before design.js loads. */
export function host(): GessoHost {
  const h = globalThis.__gesso;
  if (!h) throw new Error('gesso not booted');
  return h;
}
