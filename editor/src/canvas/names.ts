import type { Node } from '../state/types';
import { t } from '../words';

/**
 * What a field, or a value every item has, is called on the canvas and in the layers.
 * Self-contained: injected into the canvas document via Function.prototype.toString.
 */
export function sourceName(raw: string): string {
  const named: Record<string, string> = {
    $url: t('canvas.names.address'),
    $slug: t('canvas.names.last_part_of_the_address'),
    $index: t('canvas.names.number_in_the_list'),
    $published_at: t('canvas.names.date_published'),
    $updated_at: t('canvas.names.date_changed'),
  };
  return raw
    .split('.')
    .map((part) => named[part] ?? part.replace(/^\$/, '').replace(/_/g, ' '))
    .join(' ');
}

/** The part of a node that shows first: its words, or its picture. */
export function mainSource(node: Pick<Node, 'kind' | 'binding'>): string {
  const { field, href, props } = node.binding ?? {};
  return (node.kind === 'image' ? props?.src : props?.label) ?? field ?? props?.href ?? href ?? props?.alt ?? props?.datetime ?? '';
}
