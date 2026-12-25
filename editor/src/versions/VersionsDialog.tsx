import { useMemo, useState } from 'preact/hooks';
import { request } from '../api/request';
import { PagePreview } from '../canvas/PagePreview';
import type { GessoHost } from '../state';
import { placeParts } from '../parts/parts';
import { can } from '../state/role';
import type { Node, Page } from '../state/types';
import { Problem, useLoaded } from '../ui/loaded';
import { deleteVersion, restoreVersion, saveVersion, versionsUrl } from './api';
import { gistOf, picksOf } from './describe';
import { dyeTree } from './dye';
import { History, partOf, type Rows } from './History';
import { Button } from '../ui/controls';
import { Skeleton } from '../ui/kit';
import { t } from '../words';

declare global {
  var __gesso: GessoHost | undefined;
}

function host(): GessoHost {
  const h = globalThis.__gesso;
  if (!h) throw new Error(t('versions.VersionsDialog.gesso_not_booted'));
  return h;
}

/** After every waiting edit, and only if one of those did not fail. Answers whether Undo takes it back. */
export async function restoreInto(h: GessoHost, siteId: string, pageId: string, versionId: string, only?: string[]): Promise<boolean> {
  let undoable = false;
  await h.enqueuePersist(async (seen) => {
    const { root, changeId, ...page } = await restoreVersion(siteId, pageId, versionId, seen, only);
    if (!h.isNode(root)) throw new Error(t('versions.VersionsDialog.unexpected_response_from_the_server'));
    undoable = h.store.replace({ ...page, root }, changeId ?? undefined);
    return page;
  });
  return undoable;
}

/** The page as it was, with what became of its words, or both states of it. */
function Shown({ siteId, pageId, before, after, both, showBoth }: { siteId: string; pageId: string; before?: Node; after: Node; both: boolean; showBoth: (on: boolean) => void }) {
  // The words that a page says itself in a shared part stand in the blocks of the part.
  const { value: placed, error } = useLoaded((signal) => placeParts(siteId, before ? [after, before] : [after], signal), [before, after]);
  const dyed = useMemo(() => placed?.[1] && dyeTree(placed[1], placed[0]!), [placed]);
  if (error) return <Problem>{t('versions.history.versionFailed')}</Problem>;
  if (!placed) return <Skeleton label={t('versions.history.loading')} />;
  return (
    <>
      {dyed && !dyed.changed && <p class="muted">{t('versions.history.nothing')}</p>}
      {dyed && dyed.marks.length > 0 && <p class="muted">{t('versions.history.notWords')}</p>}
      {dyed?.changed && (
        <Button variant="ghost" class="history-both" aria-pressed={both} onClick={() => showBoth(!both)}>
          {both ? t('versions.history.hideBoth') : t('versions.history.showBoth')}
        </Button>
      )}
      {both && dyed?.changed ? (
        <div class="version-previews">
          {[placed[1]!, placed[0]!].map((root, i) => (
            <figure key={i}>
              <figcaption>{i ? t('versions.history.later') : t('versions.history.earlier')}</figcaption>
              <PagePreview pageId={pageId} root={root} marks={[]} title={i ? t('versions.history.later') : t('versions.history.earlier')} />
            </figure>
          ))}
        </div>
      ) : <PagePreview pageId={pageId} root={dyed?.root ?? placed[0]!} marks={dyed?.marks ?? []} title={t('versions.history.title')} />}
    </>
  );
}

export interface VersionsProps {
  onClose: () => void;
  /** An older version is the draft now, or some blocks of one, and whether Undo takes that back. */
  onRestored: (undoable: boolean, some: boolean) => void;
}

export function VersionsDialog({ onClose, onRestored }: VersionsProps) {
  const h = host();
  const page = h.useDoc((state) => state.page);
  const [both, showBoth] = useState(false);
  const siteId = page?.siteId;
  if (!page || !siteId) return null;
  const url = versionsUrl(siteId, page.id).replace('/api/editor', '');
  const writer = can('edit');
  return (
    <History<Node>
      key={page.id}
      rows={(signal, after) => request<Rows>(partOf(url, after), { signal })}
      read={(row, signal) => request<Page>(`${url}/${encodeURIComponent(row.id)}`, { signal }).then(({ root }) => {
        if (!h.isNode(root)) throw new Error(t('versions.history.versionFailed'));
        return root;
      })}
      view={(before, after) => <Shown siteId={siteId} pageId={page.id} before={before} after={after} both={both} showBoth={showBoth} />}
      gist={gistOf}
      now={page.root}
      live={page.standing?.public}
      hint={t('versions.history.restoreDraft')}
      restore={writer ? {
        label: t('versions.history.restore'),
        async run(row, only) {
          let undoable: boolean;
          try {
            undoable = await restoreInto(h, siteId, page.id, row.id, only);
          } catch (cause) {
            void h.pullPage?.().catch(() => {});
            throw cause;
          }
          onClose();
          onRestored(undoable, !!only);
        },
      } : undefined}
      picks={{ of: picksOf, label: (count) => t('versions.history.picks.blocks', { count }) }}
      keep={writer ? async (name) => {
        await h.flushPersist();
        await saveVersion(siteId, page.id, name);
      } : undefined}
      remove={can('delete') ? (row) => deleteVersion(siteId, page.id, row.id) : undefined}
      close={onClose}
    />
  );
}
