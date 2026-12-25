import { cssOk } from 'virtual:styles';
import type { StyleKey } from '../state/types';

/** Whether a style may be drawn: `Key` and the functions of `grammar.json` in gesso-core. The server also checks that the value fits the property. */
export { cssOk };

export function isStyleName(k: string): k is StyleKey {
  return cssOk(k, '0');
}
