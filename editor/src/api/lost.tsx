import type { Node } from '../state/types';
import { Button } from '../ui/controls';
import { t } from '../words';
import { messageOf } from './message';
import type { Mourning } from './mourn';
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

/** Somebody decided against the words of this person, who would not notice otherwise. */
function NotKept({ by, bringBack, letGo }: { by: string; bringBack: () => void; letGo: () => void }) {
  return (
    <section class="save-panel is-note" role="alert">
      <h2>{t('api.SaveStatus.kept_theirs', { name: by })}</h2>
      <p>{t('api.SaveStatus.yours_is_in_history')}</p>
      <div class="save-actions">
        <Button variant="primary" onClick={bringBack}>{t('api.SaveStatus.bring_mine_back')}</Button>
        <Button onClick={letGo}>{t('api.SaveStatus.use_theirs')}</Button>
      </div>
    </section>
  );
}

const isPages = (only: Mourning['only']): only is [Node, Node] => typeof only[0] === 'object';

/** The blocks that somebody else decided about are as this person had them. What they say now stays in the history. */
async function restorePage(site: string, page: string, version: string, only: string[]): Promise<void> {
  const url = './versions.js';
  const { restoreInto }: typeof import('../versions/VersionsDialog') = await (import.meta.env.DEV ? import('../versions/VersionsDialog') : import(/* @vite-ignore */ url));
  await restoreInto(globalThis.__gesso!, site, page, version, only);
}

/** Looks for it, and shows the note with the one way to have it back. */
export async function tellLost({ site, id, back = (version, only) => restorePage(site, id, version, only), only, since, show, say }: Mourning): Promise<void> {
  const [kind, names] = isPages(only) ? ['pages', changedBlocks(...only)] : ['items', only];
  const lost = await lostIn(`/sites/${encodeURIComponent(site)}/${kind}/${encodeURIComponent(id)}/versions`, names, since);
  if (!lost) return;
  const note = (
    <NotKept by={lost.by} letGo={() => show()} bringBack={() => {
      show();
      back(lost.version, lost.only).then(() => say(t('api.saves.yours_is_back')), (cause) => {
        show(note);
        say(messageOf(cause));
      });
    }} />
  );
  show(note);
}
