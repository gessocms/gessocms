import { useLayoutEffect, useRef } from 'preact/hooks';
import { CHOICES, type Choice } from '../blocks/menu';
import { blockOf } from '../blocks/registry';
import { can } from '../state/role';
import './add.css';
import { Sign } from './Sign';
import { written } from './written';
import { t } from '../words';

/** The logo and the menu belong to the header and the footer. */
const OFFERED = CHOICES.filter(({ kind }) => written(kind) && !['logo', 'menu', 'modes'].includes(kind));

/** Choose a block or a ready-made section to add. `where` says where it goes. */
export function AddSheet({ where, add, addSection, close }: {
  where: string; add: (choice: Choice) => void; addSection: () => void; close: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  useLayoutEffect(() => {
    const el = dialog.current!;
    el.showModal();
    // Closed, and not only removed, it gives the focus back.
    return () => el.close();
  }, []);
  // Without the permission to change the design, only what every page can take.
  const offered = OFFERED.filter(({ kind }) => can('design') || blockOf(kind)?.plain);
  return (
    <dialog ref={dialog} class="insert-sheet" aria-label={t('layers.QuickEdit.add_content')} onClose={close}
      onClick={(e) => e.target === dialog.current && dialog.current?.close()}>
      <header>
        <h2>{t('layers.QuickEdit.add_content')}</h2>
        <button type="button" aria-label={t('layers.QuickEdit.close')} onClick={() => dialog.current?.close()}>×</button>
      </header>
      <p>{where}</p>
      {offered.map((choice) => (
        <button type="button" class="quick-row" key={choice.id} onClick={() => add(choice)}>
          <Sign kind={choice.kind} />
          <span><strong>{choice.name}</strong><small>{choice.about}</small></span>
        </button>
      ))}
      <hr />
      <button type="button" class="quick-row" aria-haspopup="dialog" onClick={addSection}>
        <Sign kind="section" />
        <span><strong>{t('sections.AddSection.add_a_section')}</strong><small>{t('layers.AddSheet.prices_questions_opening_hours_and')}</small></span>
      </button>
    </dialog>
  );
}
