import type { ComponentChildren, JSX } from 'preact';
import { GRIP, Icon, MORE, PLUS } from '../collections/Icon';
import { Input } from '../ui/controls';
import type { FieldErrors } from '../ui/fieldErrors';
import { Menu } from '../ui/Menu';
import { moved, useFocusNext, useSortable } from '../ui/sortable';
import type { Data } from './Appearance';
import { Goal, PickLink, type Chosen } from './Goal';
import { t } from '../words';

const MOST = 40;

/** The entries of the menu: a name and where it leads. The handle in front moves one. */
export function MenuLinks({ draft, change, errors, goal }: {
  draft: Data;
  change: (draft: Data) => void;
  errors: FieldErrors;
  /** What the field for an address carries, and what is said below it. */
  goal: (field: string, href: string) => { props: JSX.IntrinsicElements['input']; note: ComponentChildren };
}) {
  const { links } = draft;
  const set = (next: Data['links']) => change({ ...draft, links: next });
  const put = (at: number, part: Partial<Data['links'][number]>) => set(links.map((link, i) => (i === at ? { ...link, ...part } : link)));
  const { list, handle, row } = useSortable(links.length, (from, to) => set(moved(links, from, to)));
  const focusNext = useFocusNext();
  const add = (link: Chosen) => {
    set([...links, { ...link, depth: 0 }]);
    // The dialog gives the cursor back to the button first.
    setTimeout(() => focusNext(() => list.current?.lastElementChild?.querySelector('input')));
  };
  return (
    <section class="ap-part">
      <h2>{t('pages.menu.menu')}</h2>
      {!links.length && <p>{t('pages.look.empty')}</p>}
      <ol class="menu-links" ref={list as never}>
        {links.map((link, i) => {
          const { props, note } = goal(`links.${i}.href`, link.href);
          return (
            <li key={i} class={`${link.depth ? 'is-under ' : ''}${row(i)}`}>
              <button {...handle(i, link.label || t('pages.Appearance.link_label'))}><Icon path={GRIP} /></button>
              <label>
                <span>{t('pages.Appearance.link_label')}</span>
                <Input maxLength={60} value={link.label} onInput={(e) => put(i, { label: e.currentTarget.value })} {...errors.at(`links.${i}.label`)} />
              </label>
              <div>
                <span aria-hidden="true">{t('pages.Appearance.link_destination')}</span>
                <Goal name={t('pages.Appearance.link_destination')} value={link.href} input={props}
                  change={(href, label) => put(i, { href, label: link.label || label.slice(0, 60) })} />
              </div>
              <Menu variant="ghost" class="g-close" aria-label={t('collections.ItemList.more_for', { name: link.label || link.href })} label={<Icon path={MORE} size={18} />}>
                {i > 0 && <button type="button" onClick={() => put(i, { depth: link.depth ? 0 : 1 })}>{link.depth ? t('pages.look.notUnder') : t('pages.look.under')}</button>}
                <button type="button" class="danger" onClick={() => set(links.filter((_, j) => j !== i))}>{t('pages.look.remove')}</button>
              </Menu>
              {errors.note(`links.${i}.label`)}
              {note}
            </li>
          );
        })}
      </ol>
      <PickLink disabled={links.length >= MOST}
        choose={({ href, label }) => add({ href, label: label.slice(0, 60) })}
        type={() => add({ href: '', label: '' })}
      >
        <Icon path={PLUS} /> {t('pages.look.add')}
      </PickLink>
    </section>
  );
}
