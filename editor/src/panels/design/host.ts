import type { GessoHost } from '../../state';
import { t } from '../../words';

declare global {
  var __gesso: GessoHost | undefined;
}

/** The main bundle installs this before design.js loads. */
export function host(): GessoHost {
  const h = globalThis.__gesso;
  if (!h) throw new Error(t('panels.design.host.gesso_not_booted'));
  return h;
}
