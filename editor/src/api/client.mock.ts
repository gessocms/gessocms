import type { ApiClient } from './client';
import { fixturePages } from './fixtures';

const clone = <T,>(v: T): T => structuredClone(v);

export function createMockClient(): ApiClient {
  return {
    async listPages() {
      return fixturePages.map(({ id, name }) => ({ id, name }));
    },
    async getPage(id) {
      const p = fixturePages.find((x) => x.id === id);
      if (!p) throw new Error(`page ${id} not found`);
      return clone(p);
    },
  };
}
