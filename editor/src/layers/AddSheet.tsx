import { useEffect, useLayoutEffect, useRef, useState } from 'preact/hooks';
import { addonChoice, loadAddonBlocks } from '../blocks/addons';
import { CHOICES, type Choice } from '../blocks/menu';
import { blockOf } from '../blocks/registry';
import { can } from '../state/role';
import './add.css';
import { Sign } from './Sign';
import { written } from './written';
import { t } from '../words';

/** The logo, the menu and the like belong to the header and the footer. */
const OFFERED = CHOICES.filter(({ kind }) => written(kind) && !['logo', 'menu', 'modes', 'languages', 'table'].includes(kind));
/** Boxes with words in them. Whoever may change the design finds them by their name, and the list stays short. */
const NAMED = CHOICES.filter(({ kind }) => ['table', 'list', 'quote', 'tabs'].includes(kind));

/** Whether every typed word starts a word of a text. */
function finds(typed: string): (text: string) => boolean {
  const plain = (text: string) => text.normalize('NFKD').replace(/\p{M}/gu, '').toLowerCase();
  const wanted = plain(typed).split(/\s+/).filter(Boolean);
  return (text) => {
    const words = plain(text).split(/[\s/,().-]+/);
    return wanted.every((word) => words.some((each) => each.startsWith(word)));
  };
}

/** Choose a block or a ready-made section to add. `where` says where it goes. */
export function AddSheet({ where, search, add, addSection, close }: {
  where: string; /** Opened with a key: the cursor is in the field. */ search?: boolean; add: (choice: Choice) => void; addSection: () => void; close: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  useLayoutEffect(() => {
    const el = dialog.current!;
    el.showModal();
    // Closed, and not only removed, it gives the focus back. Nobody closed it then: what comes instead stays.
    const quiet = (e: Event) => e.stopImmediatePropagation();
    return () => (el.addEventListener('close', quiet, true), el.close());
  }, []);
  // Without the permission to change the design, only what every page can take.
  const [typed, type] = useState('');
  const fits = finds(typed);
  const [others, bring] = useState<Choice[]>([]);
  useEffect(() => {
    const site = globalThis.__gesso?.store.getState().page?.siteId;
    let live = true;
    // Without them the others can still be added.
    if (site && can('design')) loadAddonBlocks(site).then((all) => live && bring(all.map(addonChoice)), () => {});
    return () => void (live = false);
  }, []);
  const offered = [...(typed.trim() && can('design') ? NAMED : []), ...OFFERED, ...others].filter((choice) => (can('design') || blockOf(choice.kind)?.plain) && fits(`${choice.name} ${choice.about} ${choice.search ?? ''}`));
  const section = fits(`${t('sections.AddSection.add_a_section')} ${t('layers.AddSheet.prices_questions_opening_hours_and')}`);
  return (
    <dialog ref={dialog} class="insert-sheet" aria-label={t('layers.QuickEdit.add_content')} onClose={close}
      onClick={(e) => e.target === dialog.current && dialog.current?.close()}>
      <header>
        <h2>{t('layers.QuickEdit.add_content')}</h2>
        <button type="button" aria-label={t('layers.QuickEdit.close')} onClick={() => dialog.current?.close()}>×</button>
      </header>
      <p>{where}</p>
      <input type="search" class="g-input" aria-label={t('layers.AddSheet.search_what_to_add')} placeholder={t('layers.AddSheet.search')} autofocus={search} value={typed}
        onInput={(e) => type(e.currentTarget.value)}
        onKeyDown={(e) => {
          const rows = [...dialog.current!.querySelectorAll<HTMLElement>('.quick-row')];
          if (e.key === 'ArrowDown') e.preventDefault(), rows[0]?.focus();
          else if (e.key === 'Enter' && !e.isComposing) e.preventDefault(), rows[0]?.click();
        }} />
      <div role="group" aria-label={t('layers.AddSheet.what_can_be_added')} onKeyDown={(e) => {
        const by = { ArrowDown: 1, ArrowUp: -1 }[e.key];
        const rows = [...e.currentTarget.querySelectorAll<HTMLElement>('.quick-row')];
        const at = rows.indexOf(document.activeElement as HTMLElement);
        if (!by || at < 0) return;
        e.preventDefault();
        (rows[at + by] ?? (by < 0 ? dialog.current!.querySelector<HTMLElement>('input') : null))?.focus();
      }}>
      {offered.map((choice) => (
        <button type="button" class="quick-row" key={choice.id} onClick={() => add(choice)}>
          <Sign kind={choice.kind} />
          <span><strong>{choice.name}</strong><small>{choice.about}</small></span>
        </button>
      ))}
      {!offered.length && !section && <p role="status">{t('layers.AddSheet.nothing_is_called_that')}</p>}
      {section && offered.length > 0 && <hr />}
      {section && <button type="button" class="quick-row" aria-haspopup="dialog" onClick={addSection}>
        <Sign kind="section" />
        <span><strong>{t('sections.AddSection.add_a_section')}</strong><small>{t('layers.AddSheet.prices_questions_opening_hours_and')}</small></span>
      </button>}
      </div>
    </dialog>
  );
}
