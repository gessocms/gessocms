import { expect, it } from 'vitest';
import { isNode } from '../state/guards';
import { starters } from './Dashboard';

type Tree = { kind: string; text?: string; props?: object; children?: Tree[] };
type File = {
  id: string;
  name: string;
  description: string;
  pages: { tree: Tree }[];
  collections?: { slug: string; template?: { tree: Tree } }[];
};

const files = Object.values(import.meta.glob<File>('../../../templates/*.json', { eager: true, import: 'default' }));

it('describes every starter in the words of its file', () => {
  const shipped = files.map(({ id, name, description }) => ({ id, name, detail: description }));
  const byId = (a: { id: string }, b: { id: string }) => a.id.localeCompare(b.id);
  expect(shipped).toHaveLength(8);
  expect([...starters].sort(byId)).toEqual(shipped.sort(byId));
});

it('ships only pages and layouts that the editor can open', () => {
  // As the server sends them.
  const words: Record<string, string> = { heading: 'text', text: 'text', link: 'text', embed: 'text', accordion: 'text', button: 'label' };
  const own = (value: unknown) => (typeof value === 'string' && value.startsWith('picture:') ? '/media/shop.jpg' : value);
  const sent = ({ text = '', props, children = [], ...node }: Tree): object => ({
    ...node,
    props: { ...(words[node.kind] && { [words[node.kind]]: text }), ...Object.fromEntries(Object.entries(props ?? {}).map(([key, value]) => [key, own(value)])) },
    children: children.map(sent),
  });
  for (const file of files) {
    const trees = [...file.pages, ...(file.collections ?? []).flatMap(c => c.template ?? [])].map(p => p.tree);
    for (const tree of trees) expect(isNode(sent(tree)), file.id).toBe(true);
  }
});
