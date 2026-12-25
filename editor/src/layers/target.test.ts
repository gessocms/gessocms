// @vitest-environment jsdom
import { expect, it } from 'vitest';
import type { Node, Patch } from '../state/types';
import { targetOf, withTarget } from './target';

it('dials the number that is read, however it is written', () => {
  for (const [href, was, now, next] of [
    ['tel:+492215550142', '+49 221 555 0142', '+49 221 555 0777', 'tel:+492215550777'],
    ['tel:+492215550142', 'Call +49 (0)221 555-0142', 'Call +49 (0)221 555-0777', 'tel:+492215550777'],
    ['tel:05550100', '0555 0100', '0201 118', 'tel:0201118'],
    // Written as at home, with the country in the link.
    ['tel:+492215550142', '0221 / 555 0142', '0221 / 555 0777', 'tel:+492215550777'],
    ['tel:+15550100142', '(555) 010-0142', '(555) 010-0177', 'tel:+15550100177'],
    ['tel:+492215550142', '0221 555 0142', '+43 1 555 0777', 'tel:+4315550777'],
    ['mailto:hello@example.com', 'hello@example.com', 'rosa@casa.test', 'mailto:rosa@casa.test'],
    ['mailto:hello@example.com?subject=Hi', 'Write to Hello@example.com', 'Write to rosa@casa.test', 'mailto:rosa@casa.test?subject=Hi'],
    // Half a number is none yet, and words lead where the number did.
    ['tel:+492215550142', '+49 221 555 0142', '+4', 'tel:+492215550142'],
    ['tel:+492215550142', '+49 221 555 0142', 'Call us', 'tel:+492215550142'],
  ]) expect(targetOf(href, was, now), `${was} > ${now}`).toBe(next);
});

it('leaves a link alone that never said where it leads', () => {
  for (const [href, was, now] of [
    ['tel:+492215550142', 'Call us', '+49 221 555 0777'],
    ['tel:+492215550142', '+49 30 111 2222', '+49 221 555 0777'],
    ['mailto:shop@example.com', 'hello@example.com', 'rosa@casa.test'],
    ['mailto:%', 'hello@example.com', 'rosa@casa.test'],
    ['/contact', '+49 221 555 0142', '+49 221 555 0777'],
  ]) expect(targetOf(href, was, now), href).toBeUndefined();
});

const apply = (node: Node, patch: Patch) => {
  for (const op of patch) if (op.op === 'set' && 'prop' in op) (node.props as Record<string, unknown>)[op.prop] = op.value;
};
const write = (node: Node, prop: string, value: string) => apply(node, withTarget(node, [{ op: 'set', id: node.id, prop, value } as Patch[number]]));
const button = () => ({ id: 'b', kind: 'button', props: { label: '0555 0100', href: 'tel:05550100' }, children: [] }) as unknown as Node;

it('follows a number that is typed letter by letter, and starts again after it', () => {
  const node = button();
  const at = () => (node.props as { href: string }).href;
  for (const label of ['0555 010', '0555', '', '0', '0201', '0201 1', '0201 118']) write(node, 'label', label);
  expect(at()).toBe('tel:0201118');
  dispatchEvent(new CustomEvent('gesso:writing', { detail: false }));
  // The button was given other words later: it leads to the number that was there last.
  for (const label of ['0201', '', 'Call us']) write(node, 'label', label);
  expect(at()).toBe('tel:0201118');
  write(node, 'label', '0555 0999');
  expect(at()).toBe('tel:05550999');

  const words = button();
  for (const label of ['0555', 'Call us']) write(words, 'label', label);
  expect((words.props as { href: string }).href).toBe('tel:05550100');
});

it('follows inside a text, also while the editor on the page goes on sending the old link', () => {
  const link = (href: string, text: string) => `<p>Call <a href="${href}">${text}</a> or <a href="/contact">write 0555 0100</a>.</p>`;
  const node = { id: 't', kind: 'text', props: { rich: true, text: link('tel:05550100', '<b>0555 0100</b>') }, children: [] } as unknown as Node;
  const text = () => (node.props as { text: string }).text;
  for (const typed of ['0555 01', '0', '0201', '0201 118']) write(node, 'text', link('tel:05550100', `<b>${typed}</b>`));
  expect(text()).toBe(link('tel:0201118', '<b>0201 118</b>'));
  dispatchEvent(new CustomEvent('gesso:writing', { detail: false }));
  write(node, 'text', link('tel:05550100', '<b>0201 119</b>'));
  expect(text()).toBe(link('tel:0201119', '<b>0201 119</b>'));
  // Nothing to store when only the link was brought in line again.
  expect(withTarget(node, [{ op: 'set', id: 't', prop: 'text', value: link('tel:05550100', '<b>0201 119</b>') }])).toEqual([]);
  // Another link that somebody chose stays.
  write(node, 'text', link('tel:112', '<b>0201 119</b>'));
  expect(text()).toBe(link('tel:112', '<b>0201 119</b>'));
});
