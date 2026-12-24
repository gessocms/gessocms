import { overlapLabel } from '../../api/fieldLabels';
import { isRecord } from '../../state/guards';
import { findNode } from '../../state/find';
import type { Node } from '../../state/types';
import { t } from '../../words';

/** One thing that is no longer what a suggestion was made for. As `gesso_core::suggest::Difference`. */
export interface Difference {
  node: string;
  field: string;
  gone: boolean;
  old: unknown;
  suggested: unknown;
  current: unknown;
}

/** A refused Keep: what somebody wrote since, and the revision that shows it. */
export interface SuggestionClash {
  message: string;
  revision: number;
  differences: Difference[];
}

export function clashOf(body: unknown): SuggestionClash | undefined {
  if (!isRecord(body) || typeof body.revision !== 'number' || !Array.isArray(body.differences)) return;
  return { message: String(body.message ?? ''), revision: body.revision, differences: body.differences as Difference[] };
}

const plain = (html: string) => html.replace(/<br\s*\/?>|<\/(p|li|h\d)>/gi, '\n').replace(/<[^>]+>/g, '').trim();

function shown(value: unknown, none: string): string {
  if (value === null || value === undefined) return none;
  if (typeof value === 'string') return plain(value) || t('panels.suggestion.empty');
  return typeof value === 'object' ? JSON.stringify(value) : String(value);
}

/** The three texts of a difference, and what they are about. */
export function rowOf(d: Difference, root: Node): { what: string; before: string; suggested: string; now: string } {
  const node = findNode(root, d.node);
  const block = d.field === 'block';
  // Both sides hold the same words when only its place is in question.
  const moved = block && d.old !== null && d.old === d.suggested;
  return {
    what: node ? overlapLabel(node.kind, d.field) : t('panels.suggestion.gone'),
    before: shown(d.old, t('panels.suggestion.empty')),
    suggested: moved ? t('panels.suggestion.moved') : shown(d.suggested, block ? t('panels.suggestion.removed') : t('panels.suggestion.empty')),
    now: d.gone ? t('panels.suggestion.gone') : moved && d.current === null ? t('panels.suggestion.moved') : shown(d.current, t('panels.suggestion.empty')),
  };
}
