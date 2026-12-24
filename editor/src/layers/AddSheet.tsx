import menu from 'virtual:blocks/menu';
import { useLayoutEffect, useRef } from 'preact/hooks';
import { blockName, blockOf, OFFERED, type BlockKind } from '../blocks/registry';
import { SECTIONS } from '../sections/catalogue';
import { can } from '../state/role';
import './add.css';
import { t } from '../words';

export const SIGNS: Partial<Record<BlockKind, string>> = {
  heading: 'H',
  text: 'T',
  button: '▭',
  link: '↗',
  image: '▧',
  embed: '▣',
  'collection-list': '☰',
  part: '◫',
};
/** What a writer adds. Boxes are for building the page. */
export const CHOICES = OFFERED.filter((kind) => kind === 'collection-list' || !blockOf(kind)?.box);

/** Choose a block or a ready-made section to add. `where` says where it goes. */
export function AddSheet({ where, add, addSection, close }: {
  where: string; add: (kind: BlockKind) => void; addSection: (id: string) => void; close: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  useLayoutEffect(() => {
    const el = dialog.current!;
    el.showModal();
    // Closed, and not only removed, it gives the focus back.
    return () => el.close();
  }, []);
  // Without the permission to change the design, only what every page can take.
  const offered = CHOICES.filter((kind) => can('design') || blockOf(kind)?.plain);
  return (
    <dialog ref={dialog} class="insert-sheet" aria-label={t('layers.QuickEdit.add_content')} onClose={close}
      onClick={(e) => e.target === dialog.current && dialog.current?.close()}>
      <header>
        <h2>{t('layers.QuickEdit.add_content')}</h2>
        <button type="button" aria-label={t('layers.QuickEdit.close')} onClick={() => dialog.current?.close()}>×</button>
      </header>
      <p>{where}</p>
      {offered.map((kind) => (
        <button type="button" class="quick-row" key={kind} onClick={() => add(kind)}>
          <i aria-hidden="true">{SIGNS[kind] ?? '▫'}</i>
          <span><strong>{blockName(kind)}</strong><small>{menu[kind].about}</small></span>
        </button>
      ))}
      <h3>{t('layers.QuickEdit.ready_made_sections')}</h3>
      {SECTIONS.map(({ id, name, about }) => (
        <button type="button" class="quick-row" key={id} onClick={() => addSection(id)}>
          <i aria-hidden="true">▤</i>
          <span><strong>{name}</strong><small>{about}</small></span>
        </button>
      ))}
    </dialog>
  );
}
