import { describe, expect, it } from 'vitest';
import type { Node } from '../../state';
import { wearOps } from './apply';
import { stateAt } from './breakpoints';

const button = (style: Record<string, string>, look?: string): Node =>
  ({ id: 'b', kind: 'button', props: { label: 'Go', ...(look && { look }) }, style, children: [] }) as Node;
const second = { id: 'second', name: 'Second', builtIn: true, changed: false, style: { color: 'var(--site-ink)', padding: '11px 19px', 'hover:color': 'red' } };

describe('a button style on a block', () => {
  it('takes away what would hide the style, and nothing else', () => {
    const ops = wearOps(button({ color: '#fff', 'padding-top': '2px', margin: '8px', 'hover:color': '#000' }), second);
    expect(ops[0]).toEqual({ op: 'set', id: 'b', prop: 'look', value: 'second' });
    expect(ops.slice(1).map((op) => 'prop' in op && op.prop)).toEqual(['color', 'padding-top', 'hover:color']);
  });

  it('can be taken off', () => {
    expect(wearOps(button({}, 'second'), undefined)).toEqual([{ op: 'unset', id: 'b', prop: 'look' }]);
    expect(wearOps(button({}), undefined)).toEqual([]);
  });
});

describe('values for a state', () => {
  it('come from wider screens like the others', () => {
    const style = { color: 'red', 'hover:color': 'blue', 'mobile:hover:opacity': '0.5', 'focus:color': 'green' };
    expect(stateAt(style, '', 'hover:')).toEqual({ color: 'blue' });
    expect(stateAt(style, 'mobile:', 'hover:')).toEqual({ color: 'blue', opacity: '0.5' });
  });
});
