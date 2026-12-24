import { describe, expect, it } from 'vitest';
import { content as CONTENT } from 'virtual:blocks/start';
import blocks from '../../../crates/gesso-core/src/blocks.json';
import cases from '../../../crates/gesso-core/src/removal.cases.json';
import type { Node } from '../state/types';
import { mayRemove } from './allowed';

describe('what somebody may take away who may not change the design', () => {
  const found = new Map<string, [Node, Node]>();
  const walk = (parent: Node) => {
    for (const node of parent.children) {
      found.set(node.id, [parent, node]);
      walk(node);
    }
  };
  walk(cases.page as unknown as Node);

  it.each(cases.may)('%s goes', (id) => expect(mayRemove(...found.get(id)!)).toBe(true));
  it.each(cases.not)('%s stays', (id) => expect(mayRemove(...found.get(id)!)).toBe(false));

  it('knows what is content', () => {
    const all: { props: Record<string, { type: string; content?: boolean }> }[] = Object.values(blocks);
    const props = all.flatMap((block) => Object.entries(block.props));
    const content = new Set(props.filter(([, prop]) => prop.content).map(([name]) => name));
    expect([...content].sort()).toEqual([...CONTENT].sort());
    // One name says the same everywhere.
    expect(props.filter(([name, prop]) => content.has(name) && !prop.content)).toEqual([]);
  });
});
