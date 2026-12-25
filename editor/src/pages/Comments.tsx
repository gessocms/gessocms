import type { Node } from '../state/types';
import { Threads } from './Threads';
import { t } from '../words';

/** The comments of an item load this file too. */
export { Threads };

function blockLabel(node: Node): string {
  const props = node.props;
  const label =
    'text' in props ? props.text : 'label' in props ? props.label : 'alt' in props ? props.alt : '';
  return (label || node.content)?.trim().slice(0, 80) || node.kind.replace('-', ' ');
}

/** The comments of the page that is open in the editor. */
export function Comments({
  pageId,
  initialThread,
  onClose,
  onReveal,
}: {
  pageId: string;
  initialThread?: string;
  onClose: () => void;
  onReveal: () => void;
}) {
  const host = globalThis.__gesso!;
  const root = host.useDoc((state) => state.page?.root);
  const selection = host.useDoc((state) => state.selection);
  const find = (id: string) => (root ? host.findNode(root, id) : undefined);
  const selected = selection && selection !== root?.id ? find(selection) : undefined;
  return (
    <Threads
      initialThread={initialThread}
      onClose={onClose}
      about={{
        url: '/api/editor/pages/' + encodeURIComponent(pageId) + '/comments',
        noun: t('api.persist.page'),
        part: 'block',
        selected: selected && { id: selected.id, label: blockLabel(selected) },
        labelOf: (id) => {
          const node = find(id);
          return node && blockLabel(node);
        },
        reveal(id) {
          onReveal();
          host.store.select(id);
          document
            .querySelector<HTMLIFrameElement>('.canvas-frame')
            ?.contentWindow?.postMessage({ type: 'gesso:reveal', id }, '*');
        },
        async save() {
          await host.flushPersist();
          if (host.saveError()) throw Error(t('pages.Comments.save_the_page_before_commenting'));
        },
        hint: t('pages.Comments.select_a_block_on_the'),
      }}
    />
  );
}
