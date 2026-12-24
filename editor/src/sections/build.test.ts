import { describe, expect, it } from 'vitest';
import cases from '../../../crates/gesso-core/src/sections.cases.json';
import source from '../../../crates/gesso-core/src/sections.json';
import { isNode } from '../state/guards';
import type { Node, SectionTexts } from '../state/types';
import { buildSection, type Section } from './build';
import { sectionOp } from './catalogue';

const counted = () => {
  let n = 0;
  return () => `n${++n}`;
};
const bare = ({ props, children, ...rest }: Node): object => ({
  ...rest,
  ...(Object.keys(props ?? {}).length && { props }),
  children: children.map(bare),
});

describe('ready-made sections', () => {
  it('are built as on the server', () => {
    for (const { texts, tree } of cases.cases) {
      const built = buildSection(cases.section as unknown as Section, texts as unknown as SectionTexts, counted());
      expect(bare(built)).toEqual(bare(tree as unknown as Node));
    }
  });

  it('make blocks that can be saved', () => {
    for (const [id, section] of Object.entries(source)) expect(isNode(buildSection(section as unknown as Section, {}, counted())), id).toBe(true);
  });

  it('go after the section that is being edited, and are saved by name', () => {
    const box = (id: string): Node => ({ id, kind: 'section', props: {}, children: [{ id: id + 't', kind: 'text', props: { text: '' }, children: [] }] });
    const root: Node = { id: 'p', kind: 'page', props: {}, children: [box('a'), box('b')] };
    const op = sectionOp(root, 'at', 'opening', { title: 'Bread' })!;
    expect(op).toMatchObject({ parent: 'p', index: 1, section: { name: 'opening', texts: { title: 'Bread' } } });
    expect(op.node.children[0].props).toMatchObject({ text: 'Bread' });
    expect(sectionOp(root, null, 'opening')?.index).toBe(2);
    expect(sectionOp(root, null, 'nothing')).toBeNull();
  });
});
