import type { Tone } from '../ui/kit';
import { t } from '../words';
import type { Row } from './api';

type Count = Pick<Row, 'state' | 'texts' | 'missing' | 'outdated'> & { own: object | null; lacking?: number };

/** How far a translation is, in words and with a colour. */
export function stateOf({ own, state, texts, missing, outdated, lacking }: Count): { tone: Tone; words: string } {
  if (!own) return { tone: 'plain', words: t('languages.state.none') };
  if (state === 'done') return { tone: 'good', words: t('languages.state.done') };
  if (missing) return { tone: 'warn', words: t('languages.state.missing', { missing, texts }) };
  return { tone: 'warn', words: outdated ? t('languages.state.outdated', { count: outdated }) : lacking ? t('languages.state.lacking') : t('languages.state.layout') };
}
