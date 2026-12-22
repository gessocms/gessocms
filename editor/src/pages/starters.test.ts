import { expect, it } from 'vitest';
import { starters } from './Dashboard';

type File = { id: string; name: string; description: string };

it('describes every starter in the words of its file', () => {
  const files = import.meta.glob<File>('../../../templates/*.json', { eager: true, import: 'default' });
  const shipped = Object.values(files).map(({ id, name, description }) => ({ id, name, detail: description }));
  const byId = (a: { id: string }, b: { id: string }) => a.id.localeCompare(b.id);
  expect(shipped).toHaveLength(7);
  expect([...starters].sort(byId)).toEqual(shipped.sort(byId));
});
