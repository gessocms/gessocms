import type { Node } from '../state/types';
import { request } from './request';

/** What this person wrote, while somebody else kept their own words instead. */
export interface Lost {
  /** The version that has it. */
  version: string;
  by: string;
  /** The blocks or fields that say something else since. */
  only: string[];
}

interface Row { id: string; created_by?: string | null; created_at: number; decided_by?: string }

const told = new Set<string>();

/**
 * Looks after the changes of somebody else came in: did they decide against something of mine? The history keeps
 * it, and this is how its author hears of it. `since` is a moment of the server before those changes, and `only`
 * what they changed.
 */
export async function lostIn(versions: string, only: string[], since: number): Promise<Lost | undefined> {
  if (!only.length) return undefined;
  const me = globalThis.__gesso?.user;
  // A version that Gesso keeps every hour can be newer.
  const { versions: rows } = await request<{ versions: Row[] }>(`${versions}?limit=3`);
  const row = rows.find(({ id, created_by, created_at, decided_by }) => decided_by && created_by === me && created_at >= since && !told.has(id));
  if (!row) return undefined;
  told.add(row.id);
  return { version: row.id, by: row.decided_by!, only };
}

/** The blocks that are in both, and not the same in themselves. */
export function changedBlocks(before: Node, after: Node): string[] {
  const own = ({ children: _, ...rest }: Node) => JSON.stringify(rest);
  const old = new Map<string, string>();
  const each = (node: Node, see: (node: Node) => void) => {
    see(node);
    node.children.forEach((child) => each(child, see));
  };
  each(before, (node) => old.set(node.id, own(node)));
  const out: string[] = [];
  each(after, (node) => old.has(node.id) && old.get(node.id) !== own(node) && out.push(node.id));
  return out;
}
